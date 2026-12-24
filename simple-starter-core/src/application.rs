use crate::BoxFuture;
use crate::loaders::config_loader::global_config_load;
use crate::model::component::DefinitionTransformerRegistry;
use crate::model::context::global_context::{
    clear_config_snapshot, clear_container_snapshot, install_config_snapshot,
};
use crate::model::context::{AppContext, TaskSpawnsFactory};
use crate::model::plugin::Plugin;
use crate::utils::assembly_guard::AssemblyTask;
use crate::utils::core_util::get_config_to_struct;
use crate::utils::inner_util::{find_cycle_path, merge_toml_values};
use anyhow::{Context, anyhow};
use serde::Deserialize;
use std::collections::{HashMap, VecDeque};
use std::str::FromStr;
use std::sync::Arc;
use time::UtcOffset;
use time::macros::format_description;
use tokio::runtime::Builder;
use tokio::task::JoinSet;
use tokio_util::sync::CancellationToken;
use toml::{Value, toml};
use tracing::{debug, error, info, warn};
use tracing_appender::non_blocking::WorkerGuard;
use tracing_appender::rolling;
use tracing_subscriber::fmt::time::OffsetTime;
use tracing_subscriber::layer::SubscriberExt;
use tracing_subscriber::util::SubscriberInitExt;
use tracing_subscriber::{EnvFilter, Layer, Registry, fmt, registry};

// ==================== Application 专属类型（构建期资源签名）====================

/// Tokio runtime factory function signature
///
/// Creates a Tokio runtime instance.
///
/// ---
///
/// Tokio 运行时工厂函数签名
///
/// 创建 Tokio 运行时实例。
pub(crate) type TokioRuntimeFactory =
    Box<dyn FnOnce() -> anyhow::Result<tokio::runtime::Runtime> + Send>;

/// Log layer factory function signature
///
/// Creates a log layer instance.
///
/// ---
///
/// 日志层工厂函数签名
///
/// 创建日志层实例。
pub(crate) type LogLayersFactory =
    Box<dyn FnOnce() -> Box<dyn Layer<Registry> + Send + Sync> + Send>;

/// Startup hook function signature
///
/// Executed after the plugins' finalize and before background tasks are consumed; receives the
/// application context (`&mut AppContext`), so the hook can query components, read configuration, and
/// register background tasks.
/// Futures inside the closure must be 'static; clone the Arcs first when the container/configuration
/// must be accessed.
///
/// ---
///
/// 启动钩子函数签名
///
/// 在插件 finalize 之后、后台任务消费之前执行，接收应用上下文
/// （`&mut AppContext`）：可在钩子内查询组件、读取配置、注册后台任务。
/// 闭包内的 Future 要求 'static，需访问容器/配置时先 clone Arc。
pub(crate) type StartupHook =
    Box<dyn FnOnce(&mut AppContext) -> BoxFuture<'static, anyhow::Result<()>> + Send>;

/// Shutdown hook function signature
///
/// Executed before components are destroyed; receives the application context (`&mut AppContext`), so
/// the hook can query components and read configuration for pre-cleanup handling.
/// Futures inside the closure must be 'static; clone the Arcs first when the container/configuration
/// must be accessed.
///
/// ---
///
/// 关闭钩子函数签名
///
/// 在组件销毁之前执行，接收应用上下文（`&mut AppContext`）：可在钩子内
/// 查询组件、读取配置做清理前处理。闭包内的 Future 要求 'static，
/// 需访问容器/配置时先 clone Arc。
pub(crate) type ShutdownHook =
    Box<dyn FnOnce(&mut AppContext) -> BoxFuture<'static, anyhow::Result<()>> + Send>;

// ==================== Application 配置映射结构 ====================

/// Basic application configuration
///
/// Corresponds to the `[app]` section in TOML
///
/// ---
///
/// 应用基础配置
///
/// 对应 TOML 中的 `[app]` 节
#[derive(Deserialize, Debug)]
pub(crate) struct AppConfig {
    /// Activated environment profile (e.g. "dev", "prod"); corresponds to loading
    /// application-{profile}.toml
    ///
    /// ---
    ///
    /// 激活的环境配置 (例如: "dev", "prod")，对应加载 application-{profile}.toml
    profile: Option<String>,
    /// Application name, used for log display and similar purposes
    ///
    /// ---
    ///
    /// 应用名称，用于日志显示等
    name: Option<String>,
    /// Application-wide timezone: `local` (the machine timezone) or `+HH:MM` / `-HH:MM`;
    /// defaults to `local` in the hard-coded default configuration
    ///
    /// ---
    ///
    /// 应用通用时区：`local`（本机时区）或 `+HH:MM` / `-HH:MM`；
    /// 硬编码默认配置中缺省为 `local`
    timezone: String,
    /// Whether to install the global context snapshots (the data source of `app_config` /
    /// `app_container`); defaults to `false` in the hard-coded default configuration
    ///
    /// ---
    ///
    /// 是否安装全局上下文快照（`app_config` / `app_container` 的数据来源）；
    /// 硬编码默认配置中缺省为 `false`
    enable_global_snapshot: bool,
}

impl AppConfig {
    /// Resolves the application-wide timezone (shared by log timestamps and scheduled job trigger
    /// calculations)
    ///
    /// `local` reads the machine timezone: if reading fails it falls back to UTC and returns a
    /// notice text that the logging system logs once it is ready; an explicit `+HH:MM` / `-HH:MM`
    /// that fails to parse is an error (fail-fast at startup).
    /// The offset is resolved once at startup and then frozen; it does not follow daylight saving time
    /// at runtime.
    ///
    /// ---
    ///
    /// 解析应用通用时区（日志时间戳与定时任务触发计算共用）
    ///
    /// `local` 读取本机时区：读取失败回退 UTC 并返回提示文本，由日志系统就绪后补记；
    /// 显式 `+HH:MM` / `-HH:MM` 解析失败则报错（启动期 fail-fast）。
    /// 偏移在启动时解析一次后冻结，运行期不随夏令时变化。
    fn resolve_offset(&self) -> anyhow::Result<(UtcOffset, Option<String>)> {
        match self.timezone.as_str() {
            "local" => match UtcOffset::current_local_offset() {
                Ok(offset) => Ok((offset, None)),
                Err(e) => Ok((
                    UtcOffset::UTC,
                    Some(format!(
                        "Failed to read local timezone offset ({e}); falling back to UTC"
                    )),
                )),
            },
            text => UtcOffset::parse(text, &format_description!("[offset_hour]:[offset_minute]"))
                .map(|offset| (offset, None))
                .with_context(|| {
                    format!("Invalid app.timezone '{text}' (expect \"local\" or \"+HH:MM\")")
                }),
        }
    }
}

/// Logging configuration
///
/// Corresponds to the `[logger]` section in TOML
///
/// ---
///
/// 日志配置
///
/// 对应 TOML 中的 `[logger]` 节
#[derive(Deserialize, Debug)]
pub(crate) struct LoggerConfig {
    /// Log level (TRACE, DEBUG, INFO, WARN, ERROR)
    ///
    /// ---
    ///
    /// 日志级别 (TRACE, DEBUG, INFO, WARN, ERROR)
    level: String,

    /// Whether to enable console output
    ///
    /// ---
    ///
    /// 是否开启控制台输出
    enable_console: bool,

    /// Whether to show the thread ID in log records
    ///
    /// ---
    ///
    /// 是否在日志中显示线程 ID
    with_thread_id: bool,
    /// Whether to show the thread name in log records
    ///
    /// ---
    ///
    /// 是否在日志中显示线程名称
    with_thread_name: bool,
    /// Log time format: `simple` (the default in the hard-coded default configuration) /
    /// `rfc3339` / `time_only`
    ///
    /// ---
    ///
    /// 日志时间格式：`simple`（硬编码默认配置中的缺省值）/ `rfc3339` / `time_only`
    time_format: String,

    /// Log file directory
    ///
    /// ---
    ///
    /// 日志文件路径
    log_dir: Option<String>,
    /// Log file name
    ///
    /// ---
    ///
    /// 日志文件名
    file_name: String,
    /// Maximum number of log files
    ///
    /// ---
    ///
    /// 日志文件最大数量
    max_file_number: usize,
}

/// Runtime configuration
///
/// Corresponds to the `[runtime]` section in TOML
///
/// ---
///
/// 运行时配置
///
/// 对应 TOML 中的 `[runtime]` 节
#[derive(Deserialize, Debug)]
pub(crate) struct RuntimeConfig {
    /// Number of worker threads. None = default (number of CPU cores), 1 = single-threaded runtime,
    /// >1 = multi-threaded runtime
    ///
    /// ---
    ///
    /// 工作线程数量。None=默认(CPU核数), 1=单线程运行时, >1=多线程运行时
    worker_thread_num: Option<u8>,
    /// Worker thread name
    ///
    /// ---
    ///
    /// 工作线程名称
    worker_thread_name: String,
}

/// Application builder and runtime manager
///
/// Owns lifecycle management: configuration -> logging -> runtime -> components -> plugins -> tasks
/// -> exit cleanup.
///
/// Fields are grouped into three partitions:
/// - **Internal variables**: framework-private, not operable by users.
/// - **User-operable**: opened up at build time (factories and hooks).
/// - **Context variables**: [`AppContext`], the collaboration surface for the plugin ready/finalize
///   phases (components_ready / finalize) and the startup/shutdown hooks (during the assembly phase,
///   assemble only gets [`crate::Extensions`]).
///
/// ---
///
/// 应用程序构建器和运行时管理器
///
/// 负责生命周期管理：配置 -> 日志 -> 运行时 -> 组件 -> 插件 -> 任务 -> 退出清理。
///
/// 字段按三组分区：
/// - **内部变量**：框架私有，用户不可操作。
/// - **用户可操作**：构建期开放（工厂与钩子）。
/// - **上下文变量**：[`AppContext`]，插件就绪/收尾期（components_ready / finalize）
///   与启动/关闭钩子的协作面（装配期 assemble 仅经 [`crate::Extensions`]）。
pub struct Application {
    // ==================== 内部变量（框架私有，用户不可操作）====================
    /// Registered plugin list
    ///
    /// ---
    ///
    /// 注册的插件列表
    plugins: Vec<Box<dyn Plugin>>,
    /// Cancellation token for asynchronous tasks
    ///
    /// ---
    ///
    /// 异步任务的取消令牌
    cancel_token: Option<CancellationToken>,
    /// Handle of the app core management task
    ///
    /// ---
    ///
    /// app核心管理任务句柄
    core_task_handle: Option<tokio::task::JoinHandle<()>>,
    /// Tokio runtime
    ///
    /// ---
    ///
    /// Tokio 运行时
    tokio_runtime: Option<tokio::runtime::Runtime>,
    /// Log guard (must be held so that asynchronous logs are not lost)
    ///
    /// ---
    ///
    /// 日志守卫 (必须持有以保证异步日志不丢失)
    log_guard: Option<WorkerGuard>,

    // ==================== 用户可操作（构建期开放）====================
    /// Custom Tokio runtime creation factory
    ///
    /// ---
    ///
    /// 自定义的 Tokio 运行时的创建工厂
    tokio_runtime_factory: Option<TokioRuntimeFactory>,
    /// List of custom log layer creation factories
    ///
    /// ---
    ///
    /// 自定义的日志 layer 创建工厂列表
    log_layers_factory: Vec<LogLayersFactory>,
    /// Default configuration added by the user (lower priority than configuration files, but higher
    /// than the hard-coded system defaults)
    ///
    /// ---
    ///
    /// 用户添加的默认配置 (优先级低于配置文件，但高于系统硬编码默认值)
    default_config: Vec<Value>,
    /// Startup hooks (executed after the plugins' finalize, receiving the application context)
    ///
    /// ---
    ///
    /// 启动钩子（插件 finalize 之后执行，接收应用上下文）
    startup_hooks: Vec<StartupHook>,
    /// Shutdown hooks (executed before components are destroyed, receiving the application context)
    ///
    /// ---
    ///
    /// 关闭钩子（组件销毁前执行，接收应用上下文）
    shutdown_hooks: Vec<ShutdownHook>,
    /// Custom main loop hook
    ///
    /// ---
    ///
    /// 自定义主循环钩子
    main_loop_hook: Option<Box<dyn FnOnce(Application) + Send>>,

    // ==================== 上下文变量（AppContext：插件与钩子的协作面）====================
    /// Application context (global configuration, component container, extension storage, task
    /// factory registrar)
    ///
    /// ---
    ///
    /// 应用上下文（全局配置、组件容器、扩展存储、任务工厂注册器）
    context: AppContext,
}

impl Default for Application {
    fn default() -> Self {
        Self::new()
    }
}

impl Application {
    /// Creates a new Application instance
    ///
    /// ---
    ///
    /// 创建一个新的 Application 实例
    pub fn new() -> Self {
        Application {
            plugins: Vec::new(),
            cancel_token: None,
            core_task_handle: None,
            tokio_runtime: None,
            log_guard: None,

            tokio_runtime_factory: None,
            log_layers_factory: Vec::new(),
            default_config: Vec::new(),
            startup_hooks: Vec::new(),
            shutdown_hooks: Vec::new(),
            main_loop_hook: None,

            context: AppContext::new(),
        }
    }

    /// Returns the application context (the collaboration surface for plugins and hooks: configuration,
    /// component container, extension storage, task registrar)
    ///
    /// ---
    ///
    /// 获取应用上下文（插件与钩子的协作面：配置、组件容器、扩展存储、任务注册器）
    pub fn context(&self) -> &AppContext {
        &self.context
    }

    /// Returns the mutable application context
    ///
    /// ---
    ///
    /// 获取可变的应用上下文
    pub fn context_mut(&mut self) -> &mut AppContext {
        &mut self.context
    }

    /// Returns an immutable reference to the Tokio runtime
    ///
    /// ---
    ///
    /// 获取不可变的 Tokio 运行时引用
    pub fn get_runtime_as_ref(&self) -> &tokio::runtime::Runtime {
        self.tokio_runtime.as_ref().unwrap()
    }

    /// Returns a mutable reference to the Tokio runtime
    ///
    /// ---
    ///
    /// 获取可变的 Tokio 运行时引用
    pub fn get_runtime_as_mut(&mut self) -> &mut tokio::runtime::Runtime {
        self.tokio_runtime.as_mut().unwrap()
    }

    /// Sets a custom Tokio runtime creation factory
    ///
    /// ---
    ///
    /// 设置自定义的 Tokio 运行时的创建工厂
    pub fn set_tokio_runtime_factory<F>(mut self, factory: F) -> Self
    where
        F: FnOnce() -> anyhow::Result<tokio::runtime::Runtime> + Send + 'static,
    {
        self.tokio_runtime_factory = Some(Box::new(factory));
        self
    }

    /// Adds a custom log layer creation factory
    ///
    /// ---
    ///
    /// 添加自定义的日志 layer 创建工厂
    pub fn add_log_layer_factory<L>(mut self, layer: L) -> Self
    where
        L: FnOnce() -> Box<dyn Layer<Registry> + Send + Sync> + Send + 'static,
    {
        self.log_layers_factory.push(Box::new(layer));
        self
    }

    /// Adds default configuration (lower priority than configuration files, but higher than the
    /// hard-coded system defaults)
    ///
    /// ---
    ///
    /// 添加默认配置 (优先级低于配置文件，但高于系统硬编码默认值)
    pub fn add_default_config(mut self, config: Value) -> Self {
        self.default_config.push(config);
        self
    }

    /// Registers a plugin
    ///
    /// ---
    ///
    /// 注册插件
    pub fn register_plugin<T: Plugin + 'static>(mut self, plugin: T) -> Self {
        self.plugins.push(Box::new(plugin));
        self
    }

    /// Adds a startup hook (executed after the plugins' finalize and before background tasks are
    /// consumed)
    ///
    /// The hook receives `&mut AppContext`: it can query components, read configuration, and register
    /// background tasks (task factories have not been consumed yet at this point, so tasks registered
    /// inside the hook still take effect).
    /// Futures inside the closure must be 'static; clone the Arcs first when the
    /// container/configuration must be accessed.
    ///
    /// ---
    ///
    /// 添加启动钩子（插件 finalize 之后、后台任务消费之前执行）
    ///
    /// 钩子接收 `&mut AppContext`：可查询组件、读取配置、注册后台任务
    /// （此时任务工厂尚未被消费，钩子内注册的任务依然生效）。
    /// 闭包内的 Future 要求 'static，需访问容器/配置时先 clone Arc。
    pub fn add_startup_hook<F, Fut>(mut self, hook: F) -> Self
    where
        F: FnOnce(&mut AppContext) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        self.startup_hooks
            .push(Box::new(move |ctx| Box::pin(hook(ctx))));
        self
    }

    /// Adds a shutdown hook (executed before components are destroyed)
    ///
    /// The hook receives `&mut AppContext`: it can query components and read configuration for
    /// pre-cleanup handling.
    /// Futures inside the closure must be 'static; clone the Arcs first when the
    /// container/configuration must be accessed.
    ///
    /// ---
    ///
    /// 添加关闭钩子（组件销毁之前执行）
    ///
    /// 钩子接收 `&mut AppContext`：可查询组件、读取配置做清理前处理。
    /// 闭包内的 Future 要求 'static，需访问容器/配置时先 clone Arc。
    pub fn add_shutdown_hook<F, Fut>(mut self, hook: F) -> Self
    where
        F: FnOnce(&mut AppContext) -> Fut + Send + 'static,
        Fut: Future<Output = anyhow::Result<()>> + Send + 'static,
    {
        self.shutdown_hooks
            .push(Box::new(move |ctx| Box::pin(hook(ctx))));
        self
    }

    /// Sets a custom main loop (for example, to let a GUI framework take over the main thread)
    ///
    /// The hook receives `Application` by value; when the main loop ends and the Application is
    /// destructed (Drop), the shutdown flow runs automatically. If the main loop never returns (for
    /// example, a GUI framework terminates the process directly through `std::process::exit`, skipping
    /// all destructors), Drop is not triggered, and `drop(application)` must be called manually before
    /// the process exits to guarantee that the shutdown flow runs deterministically.
    ///
    /// ---
    ///
    /// 设置自定义主循环 (例如用于 GUI 框架接管主线程)
    ///
    /// 钩子按值接收 `Application`，主循环结束后 Application 析构（Drop）时
    /// 自动执行关闭流程。若主循环不返回（如 GUI 框架退出时经
    /// `std::process::exit` 直接终止进程，跳过所有析构函数），Drop 不会触发，
    /// 需在进程退出前手动 `drop(application)` 保证关闭流程确定性执行。
    pub fn set_main_loop_hook<F>(mut self, hook: F) -> Self
    where
        F: FnOnce(Application) + Send + 'static,
    {
        self.main_loop_hook = Some(Box::new(hook));
        self
    }

    /// Runs the application and returns startup errors to the caller
    ///
    /// Covers the complete initialization and lifecycle management. Returns `Err` when configuration loading,
    /// logging initialization, runtime initialization, plugin assembly or startup hooks fail; partially initialized
    /// resources are still cleaned up by the `Drop` shutdown path. Prefer this entry point in CLI programs that need
    /// to return a non-zero exit code or in integration tests that assert startup failures.
    ///
    /// ---
    ///
    /// 运行应用程序并向上返回启动错误
    ///
    /// 包含完整的初始化和生命周期管理。配置加载、日志初始化、运行时初始化、插件装配或启动钩子失败时返回 `Err`；
    /// 已部分初始化的资源仍由 `Drop` 关闭流程清理。CLI 程序需要返回非零退出码、集成测试需要断言启动失败时优先使用此入口。
    pub fn try_run(mut self) -> anyhow::Result<()> {
        // 1. 加载全局配置并写入应用上下文
        let (merged_config, config_files, placeholder_resolutions) =
            global_config_load(self.get_merged_default_config())
                .context("Configuration load failed")?;
        self.context
            .set_config(Arc::new(merged_config))
            .map_err(|_| anyhow!("Failed to set global config (already initialized)"))?;

        // 2. 读取应用基础配置（含通用时区、全局快照开关）
        let app_config: AppConfig = get_config_to_struct(self.context.config(), "app")
            .context("Failed to read app config")?;

        // 全局快照默认关闭：需要 `app_config` / `app_container` 时在 `[app]` 显式开启
        let config_snapshot_installed = app_config.enable_global_snapshot;
        if config_snapshot_installed {
            // 配置加载完成：安装全局配置快照（此后任意阶段可经 `app_config` 读取，
            // 窗口持续至组件销毁完成、关闭流程最后一步清空）
            install_config_snapshot(self.context.config());
        }

        // 3. 初始化 Tracing 日志系统（时间戳时区取自应用通用时区）
        self.init_tracing(&app_config)
            .context("Tracing init failed")?;

        // 安装回执须在日志系统就绪后补记：安装点在日志初始化之前，此时尚无订阅者
        if config_snapshot_installed {
            info!("Global config snapshot installed: [app_config]");
        }

        // 配置来源日志须在日志系统就绪后补记：配置加载早于日志初始化，此时才能落盘/输出
        if config_files.is_empty() {
            debug!("No user configuration file found (application.toml / profile)");
        } else {
            for path in &config_files {
                info!("Loaded configuration file: {}", path.display());
            }
        }

        // 占位符解析回执：只记录配置路径与环境变量名，不记录解析后的值
        for item in &placeholder_resolutions {
            if item.used_default {
                info!(
                    "Resolved configuration placeholder: [{}] using default value (environment variable '{}' is unset)",
                    item.config_path, item.env_var
                );
            } else {
                info!(
                    "Resolved configuration placeholder: [{}] from environment variable '{}'",
                    item.config_path, item.env_var
                );
            }
        }

        // 4. 打印关键配置信息
        if let Some(ref profile) = app_config.profile {
            info!("Active configuration profile: '{}'", profile);
        } else {
            debug!("Using default configuration (no profile activated)");
        }

        // 5. 初始化 Tokio 运行时
        self.init_runtime()
            .context("Failed to initialize tokio runtime")?;

        // 6. 执行启动方法
        self.start(app_config.enable_global_snapshot)
            .context("Failed to start application")?;

        // 7. 启动运行阶段
        let cancel_token = CancellationToken::new();
        let task_spawns_factory = self.context.take_task_spawns();
        let has_main_loop_hook = self.main_loop_hook.is_some();
        if let Some(main_loop_hook) = self.main_loop_hook.take() {
            if !task_spawns_factory.is_empty() {
                // 有自定义主循环，并且后台任务工厂不为空，将app核心管理任务作为一个普通的任务提交到运行时中
                let token_for_wait = cancel_token.clone();
                let core_task_handle =
                    self.tokio_runtime
                        .as_ref()
                        .unwrap()
                        .handle()
                        .spawn(app_core_task_spawn(
                            cancel_token.clone(),
                            app_config,
                            task_spawns_factory,
                            has_main_loop_hook,
                            async move {
                                token_for_wait.cancelled().await;
                            },
                        ));
                // 保存cancel_token用于在shutdown时取消异步任务
                self.cancel_token = Some(cancel_token);
                // 保存core_task_handle用于在shutdown时等待其结束
                self.core_task_handle = Some(core_task_handle);
            }
            main_loop_hook(self);
            // Application 所有权移交主循环钩子，主循环结束析构时自动执行关闭流程
            // （见 Drop 实现）。若主循环不返回（进程经 std::process::exit 直接退出），
            // 不会析构，此时需由用户在进程退出前手动 drop(application) 兑底。
        } else {
            // 没有自定义主循环，将app核心管理任务作为主循环任务执行
            self.tokio_runtime
                .as_ref()
                .unwrap()
                .block_on(app_core_task_spawn(
                    cancel_token,
                    app_config,
                    task_spawns_factory,
                    has_main_loop_hook,
                    shutdown_signal(),
                ));
            // 核心任务结束后，由 Drop 兑底执行清理（见 Drop 实现）
        }

        Ok(())
    }

    /// Runs the application, printing startup errors to stderr
    ///
    /// Thin wrapper around [`try_run`](Self::try_run): on startup failure it prints the error chain to stderr and
    /// returns, relying on `Drop` to clean up partially initialized resources.
    ///
    /// ---
    ///
    /// 运行应用程序，启动失败时向 stderr 打印错误
    ///
    /// [`try_run`](Self::try_run) 的薄包装：启动失败时把错误链打印到标准错误后返回，由 `Drop` 负责清理已部分初始化的资源。
    pub fn run(self) {
        if let Err(err) = self.try_run() {
            eprintln!("FATAL: {err:?}");
        }
    }

    /// Returns the hard-coded system default configuration
    ///
    /// ---
    ///
    /// 获取系统硬编码的默认配置
    fn get_app_default_config(&self) -> Value {
        let default_config = toml! {
            [app]
            timezone = "local"
            enable_global_snapshot = false

            [logger]
            level = "INFO"

            enable_console = true

            with_thread_id = true
            with_thread_name = true
            time_format = "simple"

            file_name = "app.log"
            max_file_number = 30

            [runtime]
            worker_thread_name = "tokio_worker"
        };
        Value::Table(default_config)
    }

    /// Returns the merged default configuration
    ///
    /// Priority (low -> high):
    /// 1. Hard-coded configuration
    /// 2. Plugin default configuration
    /// 3. Default configuration added manually by the user
    ///
    /// ---
    ///
    /// 获取合并后的默认配置
    ///
    /// 优先级 (低 -> 高):
    /// 1. 硬编码配置
    /// 2. 插件默认配置
    /// 3. 用户手动添加的默认配置
    fn get_merged_default_config(&mut self) -> Value {
        let mut final_config = self.get_app_default_config();

        for plugin in &self.plugins {
            let plugin_config = plugin.default_config();
            final_config = merge_toml_values(final_config, plugin_config);
        }

        for user_config in self.default_config.drain(..) {
            final_config = merge_toml_values(final_config, user_config);
        }

        final_config
    }

    /// Initializes the logging system
    ///
    /// Build order: base filter -> time format and timezone -> built-in console/file layers -> user
    /// custom layers.
    ///
    /// ---
    ///
    /// 初始化日志系统
    ///
    /// 构建顺序：基础 Filter → 时间格式与时区 → 内置控制台/文件层 → 用户自定义层。
    fn init_tracing(&mut self, app_config: &AppConfig) -> anyhow::Result<()> {
        let logger_config: LoggerConfig = get_config_to_struct(self.context.config(), "logger")?;

        // 1. 基础 Filter, 对所有layer生效
        let log_level = tracing::Level::from_str(&logger_config.level)
            .map_err(|_| anyhow::anyhow!("Invalid log level: {}", &logger_config.level))?;
        let filter_layer = EnvFilter::builder()
            .with_default_directive(log_level.into()) // 未设置或无有效指令时使用 [logger].level
            .with_env_var("SIMPLE_STARTER_LOG_FILTER")
            .from_env_lossy(); // 读取 SIMPLE_STARTER_LOG_FILTER；非法指令被忽略，全部无效时回退默认级别

        // 2. 决定时区：应用通用时区（日志与定时任务共用；`local` 读取失败回退 UTC）
        let (offset, offset_fallback) = app_config.resolve_offset()?;
        if self.context.set_app_offset(offset).is_err() {
            return Err(anyhow::anyhow!("Application timezone already initialized"));
        }

        // 3. 确定日志时间格式（三种预设均带 UTC 偏移，使日志行自解释）
        let time_fmt = match logger_config.time_format.as_str() {
            "simple" => format_description!(
                "[year]-[month]-[day] [hour]:[minute]:[second].[subsecond digits:6] [offset_hour sign:mandatory]:[offset_minute]"
            ),
            "rfc3339" => format_description!(
                "[year]-[month]-[day]T[hour]:[minute]:[second].[subsecond digits:6][offset_hour sign:mandatory]:[offset_minute]"
            ),
            "time_only" => format_description!(
                "[hour]:[minute]:[second].[subsecond digits:6] [offset_hour sign:mandatory]:[offset_minute]"
            ),
            other => {
                return Err(anyhow::anyhow!(
                    "Invalid logger.time_format '{other}' (expect \"simple\", \"rfc3339\" or \"time_only\")"
                ));
            }
        };

        // 4. 创建 Timer
        let timer = OffsetTime::new(offset, time_fmt);
        let format_base = fmt::format()
            .with_timer(timer)
            .with_thread_ids(logger_config.with_thread_id)
            .with_thread_names(logger_config.with_thread_name)
            .compact();

        // 5. 构建内置的控制台层
        let console_layer = if logger_config.enable_console {
            Some(
                fmt::layer()
                    .event_format(format_base.clone())
                    .with_writer(std::io::stdout),
            )
        } else {
            None
        };

        // 6. 构建内置的文件层 (按天滚动)
        let file_layer = if let Some(dir) = &logger_config.log_dir {
            // 确保目录存在
            std::fs::create_dir_all(dir).context("Failed to create log dir")?;

            // 配置按天滚动 (Daily Rolling)
            // 文件名为: <dir>/<name>.YYYY-MM-DD (例如 logs/app.log.2023-10-27)
            let file_appender = rolling::Builder::new()
                .rotation(rolling::Rotation::DAILY)
                .filename_prefix(&logger_config.file_name)
                .max_log_files(logger_config.max_file_number)
                .build(dir)
                .context("Failed to build file appender")?;

            // 创建异步非阻塞 Writer
            let (non_blocking_writer, guard) = tracing_appender::non_blocking(file_appender);
            // 保存 Guard 到 Application 实例中，让其在程序运行期间一直存在
            self.log_guard = Some(guard);

            Some(
                fmt::layer()
                    .event_format(format_base)
                    .with_writer(non_blocking_writer)
                    .with_ansi(false),
            )
        } else {
            None
        };

        let effective_level_str = filter_layer.to_string();

        // 7. 如果有自定义的日志层，则创建后添加
        let mut log_layers_vec: Vec<Box<dyn Layer<Registry> + Send + Sync>> = Vec::new();
        for log_layers_factory in self.log_layers_factory.drain(..) {
            log_layers_vec.push(log_layers_factory());
        }
        let log_layers_option = if log_layers_vec.is_empty() {
            None
        } else {
            Some(log_layers_vec)
        };
        registry()
            .with(log_layers_option)
            .with(file_layer)
            .with(console_layer)
            .with(filter_layer)
            .try_init()
            .map_err(|e| anyhow::anyhow!("Failed to init tracing: {:?}", e))?;

        // 时区回退提示（`local` 读取失败时）需要日志系统就绪后才能落盘，故在此补记
        if let Some(notice) = offset_fallback {
            warn!("{}", notice);
        }

        //打印日志启动等级
        info!(
            "Log system initialized. Effective filter: {}",
            effective_level_str
        );

        Ok(())
    }

    /// Initializes the Tokio runtime
    ///
    /// ---
    ///
    /// 初始化 Tokio 运行时
    fn init_runtime(&mut self) -> anyhow::Result<()> {
        if let Some(runtime_factory) = self.tokio_runtime_factory.take() {
            // 如果有自定义运行时工厂，则使用它创建运行时
            self.tokio_runtime = Some(runtime_factory()?);
            info!("Tokio runtime initialized");
        } else {
            // 否则根据配置创建运行时
            let runtime_config: RuntimeConfig =
                get_config_to_struct(self.context.config(), "runtime")?;
            let thread_name = runtime_config.worker_thread_name;

            let rt = match runtime_config.worker_thread_num {
                Some(n) if n == 0 => {
                    return Err(anyhow!("worker_thread_num must be > 0, got: {}", n));
                }
                // 当线程数为1并且没有自定义的主循环时创建单线程运行时
                Some(n) if n == 1 && self.main_loop_hook.is_none() => {
                    info!("Using current thread Tokio runtime");
                    Builder::new_current_thread()
                        .enable_all()
                        .thread_name(thread_name)
                        .build()
                        .context("Failed to create current thread runtime")?
                }
                Some(n) => {
                    info!("Tokio runtime using {} worker threads", n);
                    Builder::new_multi_thread()
                        .worker_threads(n as usize)
                        .enable_all()
                        .thread_name(thread_name)
                        .build()
                        .context("Failed to create multi thread runtime")?
                }
                None => {
                    info!("Using default multi thread Tokio runtime");
                    Builder::new_multi_thread()
                        .enable_all()
                        .thread_name(thread_name)
                        .build()
                        .context("Failed to create default runtime")?
                }
            };

            self.tokio_runtime = Some(rt);
        }
        Ok(())
    }

    /// Topological sort of plugins
    ///
    /// ---
    ///
    /// 插件拓扑排序
    fn sort_plugins_by_dependency(&mut self) -> anyhow::Result<()> {
        let mut plugin_map: HashMap<&'static str, Box<dyn Plugin>> = HashMap::new();
        let mut all_names = Vec::new();

        // 1. 映射插件名并检查重复
        for plugin in self.plugins.drain(..) {
            let name = plugin.name();
            if plugin_map.insert(name, plugin).is_some() {
                return Err(anyhow!("Duplicate plugin name: '{}'", name));
            }
            all_names.push(name);
        }

        let mut graph: HashMap<&'static str, Vec<&'static str>> = HashMap::new();
        let mut in_degree: HashMap<&'static str, usize> = HashMap::new();

        for &name in &all_names {
            graph.entry(name).or_default();
            in_degree.entry(name).or_insert(0);
        }

        // 2. 构建依赖图
        for &name in &all_names {
            let deps = plugin_map.get(name).unwrap().dependencies();
            for &dep in deps {
                if !plugin_map.contains_key(dep) {
                    return Err(anyhow!(
                        "Plugin '{}' depends on unregistered plugin '{}'",
                        name,
                        dep
                    ));
                }
                graph.entry(dep).or_default().push(name);
                *in_degree.get_mut(&name).unwrap() += 1;
            }
        }

        // 3. 排序
        let mut queue: VecDeque<&'static str> = VecDeque::new();
        for (&name, &deg) in &in_degree {
            if deg == 0 {
                queue.push_back(name);
            }
        }

        let mut topo_order = Vec::new();
        while let Some(name) = queue.pop_front() {
            topo_order.push(name);
            if let Some(neighbors) = graph.get(name) {
                for &neighbor in neighbors {
                    let deg = in_degree.get_mut(&neighbor).unwrap();
                    *deg -= 1;
                    if *deg == 0 {
                        queue.push_back(neighbor);
                    }
                }
            }
        }

        // 4. 环检测
        if topo_order.len() != plugin_map.len() {
            let cycle_path = find_cycle_path(&graph, &in_degree);
            return Err(anyhow!(
                "Circular dependency detected in plugins: [{}]",
                cycle_path
            ));
        }

        // 5. 重组插件列表
        self.plugins = topo_order
            .into_iter()
            .map(|name| plugin_map.remove(name).unwrap())
            .collect();

        Ok(())
    }

    /// Startup method (bootstrap phase), executed in order:
    /// 1. Plugin topological sort (dependencies before dependents)
    /// 2. Plugin assemble: assemble extension registries before components are loaded
    /// 3. Component loading: register -> build the graph and topologically sort, then create in order
    ///    -> uniform initialization
    /// 4. Plugin components_ready: obtain components and inject collaboration structures
    /// 5. Plugin finalize: consume registries, build and start services
    /// 6. Startup hooks (receiving the application context)
    ///
    /// ---
    ///
    /// 启动方法（引导阶段），按序执行：
    /// 1. 插件拓扑排序（依赖先于依赖者）
    /// 2. 插件 assemble：组件加载前装配扩展注册表（同时注册定义转换器）
    /// 3. 组件加载：定义收集与变换 → 注册 → 建图拓扑排序后按序创建 → 统一初始化
    /// 4. 插件 components_ready：获取组件、注入协作结构
    /// 5. 插件 finalize：消费注册表、构建并启动服务
    /// 6. 启动钩子（接收应用上下文）
    fn start(&mut self, enable_global_snapshot: bool) -> anyhow::Result<()> {
        // 1. 插件排序（同步）
        if !self.plugins.is_empty() {
            self.sort_plugins_by_dependency()?;
        }

        // 2. 取走装配期定义转换器注册表并加载组件（即使无 inventory 组件，转换器仍可能动态生成组件）
        let mut plugins = std::mem::take(&mut self.plugins);
        let mut startup_hooks = std::mem::take(&mut self.startup_hooks);
        let rt = self.tokio_runtime.take().unwrap();
        let app = &mut *self;

        // 装配任务 poll 段守卫：装配期（组件 create/init 的 FreezeCell 读写）
        // 仅装配任务自身可读未定型数据，外部并发读（含 spawn 的同线程任务）
        // 被运行时拒绝（返回 None）；读闸门随 poll 段自动开关
        let (result, mut plugins, assembled_count) = rt.block_on(AssemblyTask::new(async move {
            let mut assembled_count = 0usize;
            let outcome: anyhow::Result<()> = async {
                // 核心作为默认提供方：装配期开始前预置空的定义转换器注册表，插件在 assemble 中注册转换器
                let _ = app
                    .context
                    .extensions_mut()
                    .insert(DefinitionTransformerRegistry::default());

                // 3. 插件 assemble（装配期：只授予扩展存储，装配扩展注册表）
                for plugin in plugins.iter_mut() {
                    let extensions = app.context.extensions_mut();
                    match plugin.assemble(extensions).await {
                        Ok(_) => {
                            assembled_count += 1;
                            if plugin.should_log() {
                                info!("Plugin assembled: [{}]", plugin.name());
                            }
                        }
                        Err(e) => {
                            return Err(anyhow!(
                                "Plugin '{}' assemble failed: {:?}",
                                plugin.name(),
                                e
                            ));
                        }
                    }
                }

                // 4. 组件加载：取走注册表即关闭注册窗口，应用定义转换器并完成组件创建与初始化
                let transformers = app
                    .context
                    .extensions_mut()
                    .remove::<DefinitionTransformerRegistry>()
                    .expect("core pre-installed DefinitionTransformerRegistry before assemble");
                let config = app.context.config();
                if let Err(e) = app
                    .context
                    .container()
                    .load(config, enable_global_snapshot, transformers)
                    .await
                {
                    return Err(anyhow!("Component repository load failed: {:?}", e));
                }

                // 5. 插件 components_ready（组件就绪期：获取组件、注入协作结构）
                for plugin in plugins.iter_mut() {
                    let ctx = &mut app.context;
                    match plugin.components_ready(ctx).await {
                        Ok(_) => {
                            if plugin.should_log() {
                                info!("Plugin components ready: [{}]", plugin.name());
                            }
                        }
                        Err(e) => {
                            return Err(anyhow!(
                                "Plugin '{}' components_ready failed: {:?}",
                                plugin.name(),
                                e
                            ));
                        }
                    }
                }

                // 6. 插件 finalize（收尾期：消费注册表、构建并启动服务）
                for plugin in plugins.iter_mut() {
                    let ctx = &mut app.context;
                    match plugin.finalize(ctx).await {
                        Ok(_) => {
                            if plugin.should_log() {
                                info!("Plugin finalized: [{}]", plugin.name());
                            }
                        }
                        Err(e) => {
                            return Err(anyhow!(
                                "Plugin '{}' finalize failed: {:?}",
                                plugin.name(),
                                e
                            ));
                        }
                    }
                }

                // 7. 启动钩子（接收应用上下文；此时任务工厂尚未消费，钩子内可继续注册任务）
                if !startup_hooks.is_empty() {
                    for hook in startup_hooks.drain(..) {
                        if let Err(e) = hook(&mut app.context).await {
                            return Err(anyhow!("Startup hook failed: {:?}", e));
                        }
                    }
                    info!("All startup hooks executed");
                }

                Ok(())
            }
            .await;

            (outcome, plugins, assembled_count)
        }));

        // 把 runtime 放回去
        self.tokio_runtime = Some(rt);

        // 即使 start 中途失败，也保留已完成 assemble 的插件，确保 Drop -> shutdown 逆序触发其 shutdown_hook
        plugins.truncate(assembled_count);
        self.plugins = plugins;

        result
    }

    /// Shutdown flow; errors during the shutdown flow are only printed and never exit the program, so
    /// that every shutdown function gets a chance to run
    /// Called only as a Drop fallback; it does not run when the process terminates while bypassing
    /// destructors (see the Drop implementation).
    ///
    /// ---
    ///
    /// 关闭流程, 关闭流程中出现错误只打印错误不退出程序, 让每个关闭函数都能执行
    /// 仅由 Drop 兑底调用；进程绕过析构直接终止时不会执行（见 Drop 实现）。
    fn shutdown(&mut self) {
        if let Some(rt) = self.tokio_runtime.as_ref() {
            rt.block_on(async {
                // 发起异步任务取消指令
                if let Some(cancel_token) = self.cancel_token.take() {
                    cancel_token.cancel();
                }

                // 等待app核心管理任务完成
                if let Some(core_task_handle) = self.core_task_handle.take()
                    && let Err(e) = core_task_handle.await
                {
                    error!(
                        "An error occurred in the core management tasks of the app: {:?}",
                        e
                    );
                }

                // 执行用户关闭钩子（接收应用上下文；此时组件尚未销毁）
                if !self.shutdown_hooks.is_empty() {
                    let mut shutdown_hooks = std::mem::take(&mut self.shutdown_hooks);
                    for hook in shutdown_hooks.drain(..) {
                        if let Err(e) = hook(&mut self.context).await {
                            error!("Shutdown hook failed: {:?}", e);
                        }
                    }
                    info!("All shutdown hooks executed.")
                }

                // 逆序关闭插件
                if !self.plugins.is_empty() {
                    let mut plugins = std::mem::take(&mut self.plugins);
                    for mut plugin in plugins.drain(..).rev() {
                        if let Err(e) = plugin.shutdown_hook().await {
                            error!("Plugin '{}' shutdown failed: {:?}", plugin.name(), e);
                        } else if plugin.should_log() {
                            info!("Plugin shutdown: [{}]", plugin.name());
                        }
                    }
                }

                //如果组件仓库不为空，则销毁所有组件，这里判断组件仓库而不是收集的组件构造器是因为可能有运行时加进来的组件
                if !self.context.container().is_empty()
                    && let Err(e) = self.context.container().shutdown().await
                {
                    error!("Failed to destroy components: {:?}", e);
                }

                // 组件销毁完成：兜底清空全局容器与配置快照（关闭流程最后一步；未安装时为空操作，
                // 此后 `app_container` / `app_config` 返回 None；此前已持有 Arc clone 者保活可继续使用）
                clear_container_snapshot();
                clear_config_snapshot();

                info!("Application shutdown completed. Bye!");
            });
        } else {
            // 运行时尚未初始化即早退时（如 init_tracing / init_runtime 失败），仍需兜底清理已安装的全局快照
            clear_container_snapshot();
            clear_config_snapshot();
        }
    }
}

impl Drop for Application {
    /// Automatically runs the shutdown flow when the application is destroyed (fallback)
    ///
    /// - Runtime fields (`tokio_runtime`, `log_guard`, `context`, etc.) are automatically destroyed by
    ///   the compiler in reverse declaration order after `Drop::drop` finishes, so there is no need
    ///   (nor should there be) to manually drop fields.
    /// - `block_on` here runs the complete asynchronous shutdown flow (cancel tasks -> shutdown hooks
    ///   -> plugin shutdown -> component destruction).
    /// - Constraint: `Application` must not be dropped inside a Tokio runtime context (otherwise
    ///   `block_on` panics); both the GUI main thread and the CLI main thread scenarios satisfy this.
    /// - The shutdown flow is only a fallback that runs at destruction time: if the host process
    ///   terminates while bypassing destructors (for example, a GUI framework ends the process through
    ///   `std::process::exit` on exit), call `drop(application)` manually before terminating to
    ///   trigger this implementation and guarantee that the shutdown flow runs exactly once,
    ///   deterministically.
    ///
    /// ---
    ///
    /// 应用程序销毁时自动执行关闭流程（兑底）
    ///
    /// - 运行期字段（`tokio_runtime`、`log_guard`、`context` 等）在 `Drop::drop`
    ///   执行完毕后由编译器按声明逆序自动销毁，无需（也不应）手动补充字段 drop。
    /// - 此处 `block_on` 完整异步关闭流程（取消任务 → 关闭钩子 → 插件关闭 → 组件销毁）。
    /// - 约束：`Application` 不能在 Tokio 运行时上下文内 drop（否则 `block_on` panic）；
    ///   GUI 主线程与 CLI 主线程场景均满足。
    /// - 关闭流程仅在析构发生时兑底：若宿主进程绕过析构直接终止（如 GUI 框架
    ///   退出时经 `std::process::exit` 结束进程），需在终止前手动 `drop(application)`
    ///   触发本实现，保证关闭流程确定性执行一次。
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// Listens for exit signals
///
/// ---
///
/// 监听退出信号
async fn shutdown_signal() {
    let ctrl_c = async {
        tokio::signal::ctrl_c()
            .await
            .expect("failed to install Ctrl+C handler");
    };

    #[cfg(unix)]
    let terminate = async {
        tokio::signal::unix::signal(tokio::signal::unix::SignalKind::terminate())
            .expect("failed to install signal handler")
            .recv()
            .await;
    };

    #[cfg(not(unix))]
    let terminate = std::future::pending::<()>();

    tokio::select! {
        _ = ctrl_c => info!("Received SIGINT (Ctrl+C). Stopping..."),
        _ = terminate => info!("Received SIGTERM. Stopping..."),
    }
}

/// App core management task: submits the registered background tasks to the runtime and, after
/// receiving a shutdown signal, waits for all asynchronous tasks to finish cancelling
///
/// ---
///
/// app核心管理任务，该任务提交注册的后台任务到运行时中，并在收到关闭信号后等待所有异步任务取消完毕
async fn app_core_task_spawn<F>(
    cancel_token: CancellationToken,
    app_config: AppConfig,
    mut task_spawns_factory: Vec<TaskSpawnsFactory>,
    has_main_loop_hook: bool,
    // 阻塞的异步任务
    block_task: F,
) where
    F: Future<Output = ()> + Send + 'static,
{
    // 注册上来的普通任务不为空时，提交这些任务到运行时中
    let mut task_set = if !task_spawns_factory.is_empty() {
        let mut set = JoinSet::new();
        for factory in task_spawns_factory.drain(..) {
            set.spawn(factory(cancel_token.clone()));
        }
        Some(set)
    } else {
        None
    };

    info!(
        "Application {}started successfully.",
        app_config
            .name
            .as_ref()
            .map(|s| format!("[{}] ", s))
            .unwrap_or_default()
    );

    // 阻塞任务，这里会阻塞，直到收到退出信号或者被取消
    block_task.await;

    // 如果是有自定义主循环，那么取消指令由其发出，上面阻塞会释放，没有时说明是接收退出信号取消，这里在收到退出信号后发出取消信号关闭其他异步任务
    if !has_main_loop_hook {
        cancel_token.cancel();
    }

    // 普通任务内部自己处理了取消时机，即监听了取消令牌的取消信号，这里等待所有任务结束
    if let Some(mut task_set) = task_set.take() {
        while let Some(res) = task_set.join_next().await {
            if let Err(e) = res {
                error!("Task join error: {:?}", e);
            } else if let Ok(Err(e)) = res {
                error!("Task execution error: {:?}", e);
            }
        }
        info!("All tasks completed.");
    }
}
