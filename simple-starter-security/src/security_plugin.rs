//! The Security plugin.
//!
//! ---
//!
//! Security 插件。

use std::sync::Arc;

use async_trait::async_trait;
use serde::Deserialize;
use simple_starter_core::{AppContext, Extensions, Injectable, Plugin, anyhow};
use simple_starter_web::{WebExtensionRegistry, axum};
use toml::Value;

use crate::auth_middleware::{
    PermissionChecker, SecurityErrorHandler, SecurityMiddlewareState, UserInfoProvider,
    security_middleware,
};
use crate::resource::ResourceEntry;
use crate::whitelist::Whitelist;

/// Base path provider.
///
/// Used to prepend the base path of the web service to path patterns when the resource map is built.
///
/// ---
///
/// 基础路径提供者。
///
/// 用于在构建资源映射表时，为路径模式添加 Web 服务的基础路径前缀。
pub trait BasePathProvider: Injectable {
    fn base_path(&self) -> String;
}

/// Default base path provider.
///
/// Deserialized as a configuration component from the `web` node in TOML; the base path is taken from
/// `web.base_path` (defaults to an empty string in the Web plugin default configuration).
///
/// It joins the component assembly through conditional registration: this default implementation is registered when
/// the user provides no [`BasePathProvider`] implementation, and otherwise automatically steps aside in favor of the
/// user implementation.
///
/// ---
///
/// 默认基础路径提供者。
///
/// 作为配置组件从 TOML 的 `web` 节点反序列化，基础路径取自 `web.base_path`
/// （Web 插件默认配置中缺省为空字符串）。
///
/// 以条件注册方式参与组件装配：当用户未提供任何 [`BasePathProvider`] 实现时注册本默认实现，
/// 否则自动退位让位给用户实现。
#[derive(Deserialize)]
#[simple_starter_macro::configuration(prefix = "web", condition = simple_starter_core::ComponentCondition::on_missing_trait::<dyn BasePathProvider>())]
pub struct DefaultBasePathProvider {
    /// Global API path prefix (bound to the `web.base_path` configuration).
    ///
    /// ---
    ///
    /// 全局 API 路径前缀（对应配置 `web.base_path`）
    #[serde(default)]
    pub base_path: String,
}

#[simple_starter_macro::injectable]
impl BasePathProvider for DefaultBasePathProvider {
    fn base_path(&self) -> String {
        self.base_path.clone()
    }
}

/// Security plugin configuration (`[security]`).
///
/// ---
///
/// 安全插件配置（`[security]`）
#[derive(Deserialize)]
struct SecurityConfig {
    /// Whether to log security warnings (disabled by default in the plugin default configuration).
    ///
    /// ---
    ///
    /// 是否打印安全警告日志（插件默认配置中缺省关闭）
    log_warn: bool,
}

/// The Security plugin.
///
/// Provides compile-time resource collection, runtime whitelist pass-through, user authentication and permission
/// checks.
///
/// # Usage
///
/// ```no_run
/// use simple_starter_security::SecurityPlugin;
/// use simple_starter_web::WebPlugin;
///
/// simple_starter_core::Application::new()
///     .register_plugin(WebPlugin::new())
///     .register_plugin(SecurityPlugin::new()
///         .add_whitelist(Some("GET"), "/health"))
///     .run();
/// ```
///
/// All four collaborating interfaces are obtained through the component registry:
/// - [`PermissionChecker`], [`SecurityErrorHandler`] and [`BasePathProvider`] come with default implementations
///   (conditional registration; they step aside automatically when a user implementation exists);
/// - [`UserInfoProvider`] has no default implementation, and every request is rejected when it is not provided.
///
/// The user can override the default behavior by registering a custom implementation with `#[component]` +
/// `#[injectable]`.
///
/// ---
///
/// Security 插件。
///
/// 提供编译期资源收集、运行时白名单放行、用户认证、权限校验能力。
///
/// # 使用方式
///
/// ```no_run
/// use simple_starter_security::SecurityPlugin;
/// use simple_starter_web::WebPlugin;
///
/// simple_starter_core::Application::new()
///     .register_plugin(WebPlugin::new())
///     .register_plugin(SecurityPlugin::new()
///         .add_whitelist(Some("GET"), "/health"))
///     .run();
/// ```
///
/// 四个协作接口均通过组件仓库获取：
/// - [`PermissionChecker`]、[`SecurityErrorHandler`]、[`BasePathProvider`] 提供默认实现
///   （条件注册，用户实现存在时自动退位）；
/// - [`UserInfoProvider`] 无默认实现，未提供时拒绝所有请求。
///
/// 用户通过 `#[component]` + `#[injectable]` 注册自定义实现即可覆盖默认行为。
pub struct SecurityPlugin {
    whitelist: Whitelist,
}

impl Default for SecurityPlugin {
    fn default() -> Self {
        Self::new()
    }
}

impl SecurityPlugin {
    /// Creates a `SecurityPlugin` instance.
    ///
    /// ---
    ///
    /// 创建 SecurityPlugin 实例。
    pub fn new() -> Self {
        Self {
            whitelist: Whitelist::new(),
        }
    }

    /// Adds a whitelist entry.
    ///
    /// # Arguments
    /// - `method`: HTTP method such as `"GET"` or `"POST"`; `None` matches all methods
    /// - `path_pattern`: path pattern such as `"/login"` or `"/public/*"`
    ///
    /// ---
    ///
    /// 添加白名单条目。
    ///
    /// # 参数
    /// - `method`: HTTP 方法，如 `"GET"`、`"POST"`；`None` 表示所有方法
    /// - `path_pattern`: 路径模式，如 `"/login"` 或 `"/public/*"`
    pub fn add_whitelist(mut self, method: Option<&str>, path_pattern: impl Into<String>) -> Self {
        self.whitelist.add(method, path_pattern);
        self
    }

    /// Collects all security resources registered at compile time.
    ///
    /// Because resources are collected statically by `inventory` at compile time, this method can be called at any
    /// time to obtain them.
    ///
    /// ---
    ///
    /// 收集所有编译期注册的安全资源。
    ///
    /// 由于资源通过 `inventory` 在编译期静态收集，可以在任何时刻调用此方法获取。
    pub fn collect_resources() -> Vec<&'static ResourceEntry> {
        inventory::iter::<ResourceEntry>().collect()
    }
}

#[async_trait]
impl Plugin for SecurityPlugin {
    fn name(&self) -> &'static str {
        "SecurityPlugin"
    }

    fn dependencies(&self) -> &[&'static str] {
        &["WebPlugin"]
    }

    fn default_config(&self) -> Value {
        let table = toml::toml! {
            [security]
            log_warn = false
        };
        Value::Table(table)
    }

    /// Assembly phase.
    ///
    /// Verifies that WebPlugin has already assembled `WebExtensionRegistry` into the extension store (fails fast
    /// before component loading).
    ///
    /// ---
    ///
    /// 装配期。
    ///
    /// 校验 WebPlugin 已将 `WebExtensionRegistry` 装配进扩展存储（fail-fast 早于组件加载）。
    async fn assemble(&mut self, extensions: &mut Extensions) -> anyhow::Result<()> {
        extensions.get::<WebExtensionRegistry>().ok_or_else(|| {
            anyhow::anyhow!("WebExtensionRegistry not found. Did WebPlugin assemble?")
        })?;
        Ok(())
    }

    /// Component ready phase.
    ///
    /// Obtains the four collaborating interface instances from the component container (conditional registration
    /// guarantees that the default implementations exist, and they step aside automatically when a user
    /// implementation exists), builds the resource map and the security middleware state, and registers them with the
    /// `WebExtensionRegistry` of WebPlugin.
    ///
    /// ---
    ///
    /// 组件就绪期。
    ///
    /// 从组件容器获取四个协作接口实例（默认实现经条件注册保证存在、用户实现存在时自动退位），
    /// 构建资源映射表与安全中间件状态，并注册到 WebPlugin 的 `WebExtensionRegistry`。
    async fn components_ready(&mut self, ctx: &mut AppContext) -> anyhow::Result<()> {
        // 读取是否打印警告日志的配置（经 AppContext；缺省值由插件默认配置提供）
        let log_warn = ctx
            .get_config_to_struct::<SecurityConfig>("security")?
            .log_warn;

        // 获取组件（默认实现按条件注册保证存在；UserInfoProvider 无默认实现，获取失败降级为 None），
        // 容器借用在此结束，再可变借用扩展注册表
        let (base_path_provider, permission_checker, error_handler, user_info_provider) = {
            let container = ctx.container();
            (
                container.get_component_by_trait::<dyn BasePathProvider>()?,
                container.get_component_by_trait::<dyn PermissionChecker>()?,
                container.get_component_by_trait::<dyn SecurityErrorHandler>()?,
                container
                    .get_component_by_trait::<dyn UserInfoProvider>()
                    .ok(),
            )
        };

        let registry = ctx
            .get_extension_mut::<WebExtensionRegistry>()
            .ok_or_else(|| {
                anyhow::anyhow!("WebExtensionRegistry not found. Did WebPlugin assemble?")
            })?;

        // 构建资源映射表：path_pattern -> (HTTP_METHOD -> resource_id)
        let base_path = base_path_provider.base_path();
        let mut resource_map: std::collections::HashMap<
            String,
            std::collections::HashMap<String, String>,
        > = std::collections::HashMap::new();
        for entry in inventory::iter::<ResourceEntry> {
            let full_pattern = if base_path.is_empty() {
                entry.path_pattern.to_string()
            } else {
                let base = base_path.trim_end_matches('/');
                format!("{}{}", base, entry.path_pattern)
            };
            let method = entry.method.to_ascii_uppercase();

            // 运行时校验 (method, path_pattern) 唯一性
            let method_map = resource_map.entry(full_pattern.clone()).or_default();
            if let Some(existing) = method_map.get(&method) {
                return Err(anyhow::anyhow!(
                    "Duplicate route '{} {}' detected: resource_id '{}' conflicts with '{}'",
                    method,
                    full_pattern,
                    entry.resource_id,
                    existing
                ));
            }
            method_map.insert(method, entry.resource_id.to_string());
        }

        let state = SecurityMiddlewareState {
            whitelist: self.whitelist.clone(),
            user_info_provider,
            permission_checker,
            resource_map: Arc::new(resource_map),
            error_handler,
            log_warn,
        };

        registry.add_middleware(move |router| {
            router.layer(axum::middleware::from_fn_with_state(
                state,
                security_middleware,
            ))
        });

        Ok(())
    }
}
