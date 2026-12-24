//! # simple-starter procedural macro collection
//!
//! > **Experimental status**
//! >
//! > - This is an experimental 0.x release, so the public API may change in breaking ways.
//!
//! This crate provides every declarative macro of the simple-starter framework, grouped by target runtime:
//!
//! - **core**: `#[component]`, `#[provider]`, `#[configuration]`, `#[inject]`, `#[value]`,
//!   `#[injectable]`, `#[event_listener]`, `#[lifecycle]`
//! - **aop** (re-exported by `simple-starter-aop`): `#[aspect]`, `#[advise]`
//! - **web**: `#[rest_controller]`, `#[get]` / `#[post]` / `#[put]` / `#[delete]`,
//!   `#[get_mapping]` / `#[post_mapping]` / `#[put_mapping]` / `#[delete_mapping]`,
//!   `#[json_response]`
//! - **security**: `#[security]`, `#[security_controller]`, `#[security_resource]`
//! - **schedule**: `#[cron_job]`, `#[scheduled]`
//!
//! The macros only generate code and depend on no runtime crate: the expansion output references
//! the target runtime through absolute paths (such as `::simple_starter_core::...`,
//! `::simple_starter_web::...`), so business code that uses a macro must depend on the
//! corresponding runtime crate.
//!
//! # Usage
//!
//! Business code usually does **not depend on this crate directly**: the core macros are
//! re-exported by `simple-starter-core`, the AOP macros by `simple-starter-aop`, while the
//! web / security / scheduled job macros are re-exported by the corresponding plugin crates.
//!
//! The examples in the macro documentation below are marked `ignore`: they show the usage shape
//! inside the host crate and depend on business-side types (such as custom components and traits),
//! so they cannot be compiled independently inside this crate.
//!
//! ---
//!
//! # simple-starter 过程宏集合
//!
//! > **实验性状态**
//! >
//! > - 当前为 0.x 实验性版本，公开 API 可能发生破坏性变更。
//!
//! 本 crate 提供 simple-starter 框架的全部声明式宏，按目标运行时分组：
//!
//! - **core**：`#[component]`、`#[provider]`、`#[configuration]`、`#[inject]`、`#[value]`、
//!   `#[injectable]`、`#[event_listener]`、`#[lifecycle]`
//! - **aop**（由 `simple-starter-aop` 重导出）：`#[aspect]`、`#[advise]`
//! - **web**：`#[rest_controller]`、`#[get]` / `#[post]` / `#[put]` / `#[delete]`、
//!   `#[get_mapping]` / `#[post_mapping]` / `#[put_mapping]` / `#[delete_mapping]`、
//!   `#[json_response]`
//! - **security**：`#[security]`、`#[security_controller]`、`#[security_resource]`
//! - **schedule**：`#[cron_job]`、`#[scheduled]`
//!
//! 宏只生成代码，不依赖任何运行时 crate：展开结果通过绝对路径引用目标运行时
//! （如 `::simple_starter_core::...`、`::simple_starter_web::...`），因此使用宏的
//! 业务代码必须依赖对应的运行时 crate。
//!
//! # 使用方式
//!
//! 业务代码通常**不直接依赖本 crate**：核心宏由 `simple-starter-core` 重导出，
//! AOP 宏由 `simple-starter-aop` 重导出，Web / 安全 / 定时任务宏由对应插件 crate 重导出。
//!
//! 下方各宏文档中的示例标记为 `ignore`：它们展示的是宿主 crate 内的使用形态，
//! 依赖业务侧类型（如自定义组件与 trait），无法在本 crate 内独立编译。

mod aop;

mod core {
    pub(crate) mod component_macro;
    pub(crate) mod configuration_macro;
    pub(crate) mod event_listener_macro;
    pub(crate) mod injectable_macro;
    pub(crate) mod lifecycle_macro;
    pub(crate) mod provider_macro;
}

mod web {
    pub(crate) mod json_response_macro;
    pub(crate) mod rest_controller_macro;
    pub(crate) mod route_macro;
}

mod security {
    pub(crate) mod security_controller_macro;
    pub(crate) mod security_macro;
    pub(crate) mod security_utils;
}

mod schedule {
    pub(crate) mod cron_job_macro;
    pub(crate) mod scheduled_macro;
}

mod utils {
    pub(crate) mod macro_build_util;
}

use proc_macro::TokenStream;

// =============================================================================
// Core 模块宏
// =============================================================================

/// Defines a component.
///
/// This macro registers the struct with the dependency injection container.
/// It supports the `init_method` and `destroy_method` lifecycle callbacks.
///
/// Usage:
/// ```ignore
/// #[component]
/// pub struct UserService {
///     #[inject]
///     user_repository: Arc<UserRepository>,
/// }
/// ```
///
/// ---
///
/// 定义一个组件。
///
/// 该宏将结构体注册到依赖注入容器中。
/// 支持 `init_method` 和 `destroy_method` 生命周期回调。
///
/// 用法：
/// ```ignore
/// #[component]
/// pub struct UserService {
///     #[inject]
///     user_repository: Arc<UserRepository>,
/// }
/// ```
#[proc_macro_attribute]
pub fn component(args: TokenStream, item: TokenStream) -> TokenStream {
    core::component_macro::component_macro(args, item)
}

/// Generates a method-level aspect proxy (typed `Around` or lightweight `SimpleAspect`) for a trait
/// implementation.
///
/// Applied to `impl Trait for Type`, this macro generates a proxy type implementing the same
/// trait: global advice listed in `#[aspect(advice = [...])]` applies to every method, and methods
/// marked with [`#[advise(AdviceType)]`](macro@advise) add method-specific advice (global advice
/// wraps outer, method advice inner; duplicate types are applied once). Every definition of the
/// impl type is proxied; consumers inject the component by trait (`Arc<dyn Trait>`).
///
/// This macro is re-exported by the `simple-starter-aop` crate and requires `AopPlugin` to be
/// registered on the application.
///
/// Advice components are resolved by concrete type (component name is arbitrary); exactly one
/// instance per advice type is required. Advice receives `(ctx, args, next)` where `args` is the
/// owned argument tuple and `next(args)` returns the typed result. Advised methods must be
/// `async`, take `&self`, be non-generic, return `anyhow::Result<T>`, and their arguments/results
/// must satisfy the `Around` bounds (`Debug + Clone + Send + Sync + 'static` for arguments). When
/// global advice is present, every method in the impl must satisfy these requirements.
///
/// Use `#[aspect(mode = "simple", advice = [...])]` with `SimpleAspect` (`before`/`after`) instead
/// of `Around`: arguments and results are not inspected and need no extra bounds.
///
/// Usage:
/// ```ignore
/// #[aspect(advice = [AuthAspect])]
/// impl Greeter for HelloGreeter {
///     #[advise(LogAspect)]
///     async fn greet(&self, name: String) -> anyhow::Result<String> {
///         Ok(format!("Hello, {name}"))
///     }
/// }
/// ```
///
/// ---
///
/// 为 trait 实现生成方法级切面代理（强类型 `Around` 或轻量 `SimpleAspect`）。
///
/// 作用在 `impl Trait for Type` 上，宏生成一个实现同一 trait 的代理类型：
/// `#[aspect(advice = [...])]` 中的全局 advice 应用于全部方法，带
/// [`#[advise(AdviceType)]`](macro@advise) 标记的方法再追加方法级 advice（全局在外层、
/// 方法级在内层，同类型 advice 只执行一次）。该类型的所有定义都会被代理；消费方按 trait 注入
/// （`Arc<dyn Trait>`）。
///
/// 本宏由 `simple-starter-aop` crate 重导出，使用前需要在应用上注册 `AopPlugin`。
///
/// advice 组件按具体类型解析（组件名任意），每种 advice 类型必须恰好有一个实例。advice 收到
/// `(ctx, args, next)`，其中 `args` 是 owned 参数元组，`next(args)` 返回强类型结果。
/// 被通知方法必须为 `async`、`&self`、非泛型、返回 `anyhow::Result<T>`，参数与返回值需满足
/// `Around` 的约束（参数要求 `Debug + Clone + Send + Sync + 'static`）。存在全局 advice 时，
/// impl 中的每个方法都必须满足这些要求。
///
/// 使用 `#[aspect(mode = "simple", advice = [...])]` 配合 `SimpleAspect`（`before`/`after`）时，
/// 参数与返回值不被检查，也不需要额外类型约束。
#[proc_macro_attribute]
pub fn aspect(args: TokenStream, item: TokenStream) -> TokenStream {
    let item_impl = match syn::parse2::<syn::ItemImpl>(item.into()) {
        Ok(impl_block) => impl_block,
        Err(error) => return error.to_compile_error().into(),
    };
    aop::aspect_macro::aspect_on_impl(args, item_impl)
        .unwrap_or_else(|error| error.to_compile_error().into())
}

/// Marks a method inside an `#[aspect]` impl as advised.
///
/// This attribute is only a marker: it is consumed and removed by the outer [`#[aspect]`](macro@aspect)
/// macro. Using it without `#[aspect]` is a compile error.
///
/// ---
///
/// 标记 `#[aspect]` impl 中需要经过通知的方法。
///
/// 该属性仅作为标记，由外层 [`#[aspect]`](macro@aspect) 宏读取并移除；脱离 `#[aspect]`
/// 单独使用会编译报错。
#[proc_macro_attribute]
pub fn advise(_args: TokenStream, _item: TokenStream) -> TokenStream {
    syn::Error::new(
        proc_macro2::Span::call_site(),
        "#[advise(...)] must be used on a method inside an impl block annotated with #[aspect]",
    )
    .to_compile_error()
    .into()
}

/// Marks a trait implementation as available for trait object injection.
///
/// Registers `impl Trait for Type` as an injectable implementation of the trait,
/// allowing other components to inject this implementation through `Arc<dyn Trait>` or
/// `Vec<Arc<dyn Trait>>`.
///
/// Usage:
/// ```ignore
/// #[injectable]
/// impl Greeter for HelloGreeter {
///     fn greet(&self) -> String {
///         "Hello!".into()
///     }
/// }
/// ```
///
/// Note: it must be used together with a struct annotated with `#[component]`.
/// `#[injectable]` only registers the trait→type mapping; it does not register the component
/// itself.
///
/// ---
///
/// 标记一个 trait 实现可用于 trait object 注入。
///
/// 将 `impl Trait for Type` 注册为 trait 的可注入实现，
/// 允许其他组件通过 `Arc<dyn Trait>` 或 `Vec<Arc<dyn Trait>>` 注入该实现。
///
/// 用法：
/// ```ignore
/// #[injectable]
/// impl Greeter for HelloGreeter {
///     fn greet(&self) -> String {
///         "Hello!".into()
///     }
/// }
/// ```
///
/// 注意：必须搭配 `#[component]` 标注的结构体使用。
/// `#[injectable]` 仅注册 trait→type 映射，不注册组件本身。
#[proc_macro_attribute]
pub fn injectable(args: TokenStream, item: TokenStream) -> TokenStream {
    let item_impl = match syn::parse2::<syn::ItemImpl>(item.into()) {
        Ok(impl_block) => impl_block,
        Err(e) => return e.to_compile_error().into(),
    };
    core::injectable_macro::injectable_on_impl(args, item_impl)
        .unwrap_or_else(|e| e.to_compile_error().into())
}

/// Defines a component provider.
///
/// Turns a function into a component factory, used to create instances of third-party types
/// whose source code cannot be modified directly.
/// Function parameters are injected from the container by default; mark a parameter with
/// `#[value("config.path")]` to bind it directly from the merged TOML configuration instead.
/// Both synchronous and asynchronous functions are supported. The return type may be
/// `Result<T, E>` / `anyhow::Result<T>` (the macro extracts the inner type `T` as the component
/// type and propagates errors with `?`), or the component type `T` directly.
///
/// Arguments:
/// - `name`: the component instance name (optional; defaults to the short type name);
/// - `destroy_method`: destruction logic (optional; a function path or a closure expression);
/// - `condition`: registration condition (optional; evaluated once at registration time);
/// - `primary`: a value-less flag declaring this instance as the primary instance of the return
///   type, which is returned with priority when injecting by type. A type has at most one
///   primary, so this flag is typically used in scenarios with multiple instances of the same
///   type.
///
/// Usage:
/// ```ignore
/// #[provider]
/// pub fn create_http_client() -> anyhow::Result<reqwest::Client> {
///     Ok(reqwest::Client::new())
/// }
/// ```
///
/// Declaring the primary instance (multiple instances of the same type):
/// ```ignore
/// #[provider(name = "mainRedis", primary)]
/// pub fn main_redis() -> anyhow::Result<redis::Client> {
///     Ok(redis::Client::open("redis://main")?)
/// }
/// ```
///
/// ---
///
/// 定义一个组件提供者（Provider）。
///
/// 将函数转换为组件工厂，用于创建无法直接修改源码的第三方类型实例。
/// 函数参数默认从容器注入；在参数上标记 `#[value("config.path")]` 可直接从合并后的
/// TOML 配置绑定具体值。
/// 支持同步与异步函数；返回值可以是 `Result<T, E>` / `anyhow::Result<T>`
/// （宏自动提取内部类型 `T` 作为组件类型，错误经 `?` 向上传播），也可以直接返回组件类型 `T`。
///
/// 参数：
/// - `name`：组件实例名（可选，缺省取类型短名）；
/// - `destroy_method`：销毁逻辑（可选，函数路径或闭包表达式）；
/// - `condition`：注册条件（可选，注册期求值一次）；
/// - `primary`：无值标记，声明该实例为返回类型的首要（primary）实例，
///   按类型注入时优先返回。同一类型至多一个 primary，
///   因此该标记通常用于同类型多实例场景。
///
/// 用法：
/// ```ignore
/// #[provider]
/// pub fn create_http_client() -> anyhow::Result<reqwest::Client> {
///     Ok(reqwest::Client::new())
/// }
/// ```
///
/// 标记首要实例（同类型多实例场景）：
/// ```ignore
/// #[provider(name = "mainRedis", primary)]
/// pub fn main_redis() -> anyhow::Result<redis::Client> {
///     Ok(redis::Client::open("redis://main")?)
/// }
/// ```
#[proc_macro_attribute]
pub fn provider(args: TokenStream, item: TokenStream) -> TokenStream {
    core::provider_macro::provider_macro(args, item)
}

/// Defines a configuration component.
///
/// This macro registers the struct as a configuration component, and its fields are bound to
/// TOML configuration paths automatically.
///
/// Usage:
/// ```ignore
/// #[configuration(prefix = "app")]
/// pub struct AppConfig {
///     pub name: String,
///     pub port: u16,
/// }
/// ```
///
/// ---
///
/// 定义一个配置组件。
///
/// 该宏将结构体注册为配置组件，字段自动绑定 TOML 配置路径。
///
/// 用法：
/// ```ignore
/// #[configuration(prefix = "app")]
/// pub struct AppConfig {
///     pub name: String,
///     pub port: u16,
/// }
/// ```
#[proc_macro_attribute]
pub fn configuration(args: TokenStream, item: TokenStream) -> TokenStream {
    core::configuration_macro::configuration_macro(args, item)
}

/// Marks a dependency injection field.
///
/// Note: the actual logic is handled by the `component` or `provider` macros; this macro only
/// exists so that the syntax check passes. It cannot be combined with `#[value]` on the same
/// field or parameter.
///
/// Usage:
/// ```ignore
/// #[component]
/// pub struct UserService {
///     #[inject]
///     user_repository: Arc<UserRepository>,
/// }
/// ```
///
/// ---
///
/// 标记依赖注入字段。
///
/// 注意：实际逻辑在 `component` 或 `provider` 宏中处理，此宏仅用于通过语法检查。
/// 同一字段或参数上不能与 `#[value]` 同时使用。
///
/// 用法：
/// ```ignore
/// #[component]
/// pub struct UserService {
///     #[inject]
///     user_repository: Arc<UserRepository>,
/// }
/// ```
#[proc_macro_attribute]
pub fn inject(_args: TokenStream, item: TokenStream) -> TokenStream {
    item
}

/// Marks a component field or provider parameter as a configuration value binding.
///
/// The field or parameter is deserialized from the merged TOML configuration at the dot-separated
/// path (for example `env_test.rustrover_path`), and environment placeholders are already expanded.
/// The target type must satisfy `serde::de::DeserializeOwned` (typically via
/// `#[derive(serde::Deserialize)]`). It cannot be combined with `#[inject]` on the same field or
/// parameter (at most one binding attribute is allowed per target).
/// The actual binding logic is handled by the `component` or `provider` macro; this macro only
/// exists so that the syntax check passes.
///
/// Usage:
/// ```ignore
/// #[component]
/// pub struct DemoService {
///     #[value("web.port")]
///     port: u16,
/// }
/// ```
///
/// ---
///
/// 标记组件字段或 provider 参数为配置值绑定。
///
/// 字段或参数会从合并后的 TOML 配置中按点分路径（如 `env_test.rustrover_path`）
/// 反序列化，环境变量占位符此时已展开。目标类型需满足 `serde::de::DeserializeOwned`
/// （通常通过 `#[derive(serde::Deserialize)]` 实现）。同一字段或参数上不能与 `#[inject]`
/// 同时使用（每个目标最多允许一个绑定属性）。实际绑定逻辑由 `component` 或 `provider` 宏处理，
/// 此宏仅用于通过语法检查。
///
/// 用法：
/// ```ignore
/// #[component]
/// pub struct DemoService {
///     #[value("web.port")]
///     port: u16,
/// }
/// ```
#[proc_macro_attribute]
pub fn value(_args: TokenStream, item: TokenStream) -> TokenStream {
    item
}

/// Registers a container-level lifecycle callback implementation.
///
/// Applied to an `impl ComponentLifecycle for Type` block, this macro registers the
/// implementing component as a container-level lifecycle participant: after every bean has
/// completed injection and initialization, `after_all_ready` runs in creation order
/// (corresponding to Spring `SmartInitializingSingleton`); before every bean is about to be
/// destroyed, `before_destroy` runs in reverse batches (corresponding to Spring
/// `SmartLifecycle.stop()`, where the global cache is still populated and all beans are alive
/// and mutually resolvable). Both methods have a default empty implementation; override them as
/// needed.
///
/// Usage:
/// ```ignore
/// #[component]
/// pub struct HealthChecker { ... }
///
/// #[lifecycle]
/// #[async_trait::async_trait]
/// impl ComponentLifecycle for HealthChecker {
///     async fn after_all_ready(&self, container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
///         // Unified handling once all components are ready (e.g. global validation, warm-up after startup)
///         Ok(())
///     }
/// }
/// ```
///
/// Note:
/// - It must be used together with a struct annotated with `#[component]` (or `#[provider]`)
///   (the implementing component must already be registered).
/// - The callback signature carries a container `Arc` reference (consistent with the form
///   returned by `AppContext::container()`): dereference it to query directly, and call
///   `.clone()` explicitly when ownership must be propagated; declarative dependencies still go
///   through field injection.
///
/// ---
///
/// 注册容器级生命周期回调实现。
///
/// 作用在 `impl ComponentLifecycle for Type` 块上，将实现组件注册为容器级周期
/// 参与者：全部 bean 完成注入与初始化后按创建顺序执行 `after_all_ready`
/// （对应 Spring `SmartInitializingSingleton`），全部 bean 准备销毁之前按逆序
/// 批次执行 `before_destroy`（对应 Spring `SmartLifecycle.stop()`，此时全局缓存
/// 未清空、全部 bean 存活可互相解析）。两个方法均有默认空实现，按需覆写。
///
/// 用法：
/// ```ignore
/// #[component]
/// pub struct HealthChecker { ... }
///
/// #[lifecycle]
/// #[async_trait::async_trait]
/// impl ComponentLifecycle for HealthChecker {
///     async fn after_all_ready(&self, container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
///         // 全部组件就绪后统一处理（如全局校验、启动后预热）
///         Ok(())
///     }
/// }
/// ```
///
/// 注意：
/// - 必须搭配 `#[component]`（或 `#[provider]`）标注的结构体使用（实现组件需已注册）。
/// - 回调签名带容器 `Arc` 引用（与 `AppContext::container()` 返回形态一致）：
///   deref 直接查询，需传播所有权时显式 `.clone()`；声明式依赖仍走字段注入。
#[proc_macro_attribute]
pub fn lifecycle(args: TokenStream, item: TokenStream) -> TokenStream {
    let item_impl = match syn::parse2::<syn::ItemImpl>(item.into()) {
        Ok(impl_block) => impl_block,
        Err(e) => return e.to_compile_error().into(),
    };
    core::lifecycle_macro::lifecycle_on_impl(args, item_impl)
        .unwrap_or_else(|e| e.to_compile_error().into())
}

/// Registers an event listener.
///
/// Applied to an `impl EventListener<E> for Type` block, this macro registers the implementing
/// component as a listener for that event type: the publisher (a built-in framework
/// implementation that users may override by registering their own `EventPublisher`
/// implementation) collects listeners automatically during the container readiness batch
/// (`after_all_ready`), and broadcasts synchronously when an event is published.
///
/// Usage:
/// ```ignore
/// #[component]
/// pub struct UserService { ... }
///
/// #[event_listener]
/// #[async_trait::async_trait]
/// impl EventListener<UserLoginEvent> for UserService {
///     async fn on_event(&self, event: &UserLoginEvent) -> anyhow::Result<()> {
///         // Handle the login event
///         Ok(())
///     }
/// }
/// ```
///
/// Note:
/// - It must be used together with a struct annotated with `#[component]` (the listener must be
///   a registered component); the publisher collects every listener component during its init
///   phase, and the component repository holds the listeners under strong references until the
///   application ends.
///
/// ---
///
/// 注册事件监听器。
///
/// 作用在 `impl EventListener<E> for Type` 块上，将实现组件注册为该事件类型的监听器：
/// 发布器（框架内置实现，用户可注册自己的 `EventPublisher` 实现覆盖）在容器
/// 就绪批次（`after_all_ready`）自动收集，事件发布时同步广播。
///
/// 用法：
/// ```ignore
/// #[component]
/// pub struct UserService { ... }
///
/// #[event_listener]
/// #[async_trait::async_trait]
/// impl EventListener<UserLoginEvent> for UserService {
///     async fn on_event(&self, event: &UserLoginEvent) -> anyhow::Result<()> {
///         // 处理登录事件
///         Ok(())
///     }
/// }
/// ```
///
/// 注意：
/// - 必须搭配 `#[component]` 标注的结构体使用（监听器需是已注册组件）；
///   发布器 init 阶段收集全部监听器组件，监听器由组件仓库强持有至应用结束。
#[proc_macro_attribute]
pub fn event_listener(args: TokenStream, item: TokenStream) -> TokenStream {
    let item_impl = match syn::parse2::<syn::ItemImpl>(item.into()) {
        Ok(impl_block) => impl_block,
        Err(e) => return e.to_compile_error().into(),
    };
    core::event_listener_macro::event_listener_on_impl(args, item_impl)
        .unwrap_or_else(|e| e.to_compile_error().into())
}

// =============================================================================
// 定时任务模块宏
// =============================================================================

/// Defines a scheduled job (free function form).
///
/// Applied to a parameterless `async fn`, this macro registers the function as a scheduled job.
/// The trigger can be given a default value on the macro, or be left empty so that the
/// configuration supplies it (`[cron.jobs."<job name>"]`).
///
/// Usage:
/// ```ignore
/// #[cron_job("*/5 * * * * *")]  // every 5 seconds
/// async fn heartbeat_task() { /* ... */ }
///
/// #[cron_job(every = "30s")]    // fixed interval
/// async fn poll_task() { /* ... */ }
///
/// #[cron_job]                   // trigger comes from the configuration
/// async fn cleanup_task() { /* ... */ }
/// ```
///
/// ---
///
/// 定义定时任务（自由函数形态）。
///
/// 作用于无参 `async fn`，将函数注册为定时任务。触发规则可以在宏上写默认值，
/// 也可以留空由配置提供（`[cron.jobs."<任务名>"]`）。
///
/// 用法：
/// ```ignore
/// #[cron_job("*/5 * * * * *")]  // 每 5 秒
/// async fn heartbeat_task() { /* ... */ }
///
/// #[cron_job(every = "30s")]    // 固定间隔
/// async fn poll_task() { /* ... */ }
///
/// #[cron_job]                   // 触发规则来自配置
/// async fn cleanup_task() { /* ... */ }
/// ```
#[proc_macro_attribute]
pub fn cron_job(args: TokenStream, item: TokenStream) -> TokenStream {
    schedule::cron_job_macro::cron_job_macro(args, item)
}

/// Declares a component method as a scheduled job.
///
/// Applied to an `impl` block of a component type: methods marked with `#[cron_job(...)]` are
/// registered as scheduled jobs, the job body is the method itself, and its dependencies are
/// injected by the owning component during assembly.
///
/// Method requirements: `async fn`, receives only `&self`, returns `()`.
///
/// Usage:
/// ```ignore
/// #[component]
/// pub struct HeartbeatService {
///     #[inject]
///     repository: std::sync::Arc<Repository>,
/// }
///
/// #[scheduled]
/// impl HeartbeatService {
///     #[cron_job("*/5 * * * * *")]
///     async fn tick(&self) { /* ... */ }
/// }
/// ```
///
/// ---
///
/// 声明组件方法为定时任务。
///
/// 作用于组件类型的 `impl` 块：带 `#[cron_job(...)]` 标记的方法被注册为定时任务，
/// 任务体即该方法本身，依赖由所属组件在装配期完成注入。
///
/// 方法要求：`async fn`、仅接收 `&self`、返回 `()`。
///
/// 用法：
/// ```ignore
/// #[component]
/// pub struct HeartbeatService {
///     #[inject]
///     repository: std::sync::Arc<Repository>,
/// }
///
/// #[scheduled]
/// impl HeartbeatService {
///     #[cron_job("*/5 * * * * *")]
///     async fn tick(&self) { /* ... */ }
/// }
/// ```
#[proc_macro_attribute]
pub fn scheduled(args: TokenStream, item: TokenStream) -> TokenStream {
    schedule::scheduled_macro::scheduled_macro(args, item)
}

// =============================================================================
// Web 模块宏
// =============================================================================

/// RestController macro: marks the base path on an `impl` block and automatically generates
/// Axum routes for the methods that carry a mapping macro.
///
/// The return value of every method is wrapped in `Json<T>` automatically.
/// The mapping macros (`get_mapping` and friends) only act as markers and are never removed.
///
/// Usage:
/// ```ignore
/// #[component]
/// pub struct TestController {
///     #[inject]
///     student_service: Arc<StudentService>,
/// }
///
/// #[rest_controller("/test")]
/// impl TestController {
///     #[get_mapping("/student/{id}")]
///     pub async fn get_student(&self, Path(id): Path<i64>) -> StudentVO {
///         // ...
///     }
/// }
/// ```
///
/// ---
///
/// RestController 宏：用于在 impl 块上标记基础路径，并自动为带 mapping 宏的方法生成 Axum 路由。
///
/// 所有方法的返回值自动用 `Json<T>` 包裹。
/// mapping 宏（get_mapping 等）仅起标记作用，不会被移除。
///
/// 用法：
/// ```ignore
/// #[component]
/// pub struct TestController {
///     #[inject]
///     student_service: Arc<StudentService>,
/// }
///
/// #[rest_controller("/test")]
/// impl TestController {
///     #[get_mapping("/student/{id}")]
///     pub async fn get_student(&self, Path(id): Path<i64>) -> StudentVO {
///         // ...
///     }
/// }
/// ```
#[proc_macro_attribute]
pub fn rest_controller(args: TokenStream, item: TokenStream) -> TokenStream {
    web::rest_controller_macro::rest_controller_macro(args, item)
}

/// Defines a GET route.
///
/// Used on a free function; registers a GET route through the hidden `__private::RouteFactory`.
///
/// Usage:
/// ```ignore
/// #[get("/users")]
/// async fn list_users() -> Json<Vec<User>> {
///     Json(vec![])
/// }
/// ```
///
/// ---
///
/// 定义 GET 路由。
///
/// 用于自由函数上，配合隐藏的 `__private::RouteFactory` 注册 GET 路由。
///
/// 用法：
/// ```ignore
/// #[get("/users")]
/// async fn list_users() -> Json<Vec<User>> {
///     Json(vec![])
/// }
/// ```
#[proc_macro_attribute]
pub fn get(args: TokenStream, input: TokenStream) -> TokenStream {
    web::route_macro::route_macro("get", args, input)
}

/// Defines a POST route.
///
/// Used on a free function; registers a POST route through the hidden `__private::RouteFactory`.
///
/// Usage:
/// ```ignore
/// #[post("/users")]
/// async fn create_user(user: Json<CreateUser>) -> Json<User> {
///     Json(User::new())
/// }
/// ```
///
/// ---
///
/// 定义 POST 路由。
///
/// 用于自由函数上，配合隐藏的 `__private::RouteFactory` 注册 POST 路由。
///
/// 用法：
/// ```ignore
/// #[post("/users")]
/// async fn create_user(user: Json<CreateUser>) -> Json<User> {
///     Json(User::new())
/// }
/// ```
#[proc_macro_attribute]
pub fn post(args: TokenStream, input: TokenStream) -> TokenStream {
    web::route_macro::route_macro("post", args, input)
}

/// Defines a PUT route.
///
/// Used on a free function; registers a PUT route through the hidden `__private::RouteFactory`.
///
/// Usage:
/// ```ignore
/// #[put("/users/:id")]
/// async fn update_user(id: Path<i64>, user: Json<UpdateUser>) -> Json<User> {
///     Json(User::new())
/// }
/// ```
///
/// ---
///
/// 定义 PUT 路由。
///
/// 用于自由函数上，配合隐藏的 `__private::RouteFactory` 注册 PUT 路由。
///
/// 用法：
/// ```ignore
/// #[put("/users/:id")]
/// async fn update_user(id: Path<i64>, user: Json<UpdateUser>) -> Json<User> {
///     Json(User::new())
/// }
/// ```
#[proc_macro_attribute]
pub fn put(args: TokenStream, input: TokenStream) -> TokenStream {
    web::route_macro::route_macro("put", args, input)
}

/// Defines a DELETE route.
///
/// Used on a free function; registers a DELETE route through the hidden `__private::RouteFactory`.
///
/// Usage:
/// ```ignore
/// #[delete("/users/:id")]
/// async fn delete_user(id: Path<i64>) -> &'static str {
///     "deleted"
/// }
/// ```
///
/// ---
///
/// 定义 DELETE 路由。
///
/// 用于自由函数上，配合隐藏的 `__private::RouteFactory` 注册 DELETE 路由。
///
/// 用法：
/// ```ignore
/// #[delete("/users/:id")]
/// async fn delete_user(id: Path<i64>) -> &'static str {
///     "deleted"
/// }
/// ```
#[proc_macro_attribute]
pub fn delete(args: TokenStream, input: TokenStream) -> TokenStream {
    web::route_macro::route_macro("delete", args, input)
}

// --- Controller Mapping 宏 ---
// 这些宏用于标记 controller 中的方法，本身不生成代码，只作为标记供 rest_controller 宏解析。
// rest_controller 宏扫描到这些标记后不会移除它们。

/// GET route marker macro.
///
/// Applied to a method inside an `impl` block so that `#[rest_controller]` can detect it while
/// scanning.
///
/// Usage:
/// ```ignore
/// #[get_mapping("/student/{id}")]
/// pub async fn get_student(&self, id: i64) -> StudentVO { }
/// ```
///
/// ---
///
/// GET 路由标记宏。
///
/// 作用在 `impl` 块的方法上，供 `#[rest_controller]` 扫描识别。
///
/// 用法：
/// ```ignore
/// #[get_mapping("/student/{id}")]
/// pub async fn get_student(&self, id: i64) -> StudentVO { }
/// ```
#[proc_macro_attribute]
pub fn get_mapping(_args: TokenStream, input: TokenStream) -> TokenStream {
    input
}

/// POST route marker macro.
///
/// Applied to a method inside an `impl` block so that `#[rest_controller]` can detect it while
/// scanning.
///
/// Usage:
/// ```ignore
/// #[post_mapping("/students")]
/// pub async fn create_student(&self, student: StudentDTO) -> StudentVO { }
/// ```
///
/// ---
///
/// POST 路由标记宏。
///
/// 作用在 `impl` 块的方法上，供 `#[rest_controller]` 扫描识别。
///
/// 用法：
/// ```ignore
/// #[post_mapping("/students")]
/// pub async fn create_student(&self, student: StudentDTO) -> StudentVO { }
/// ```
#[proc_macro_attribute]
pub fn post_mapping(_args: TokenStream, input: TokenStream) -> TokenStream {
    input
}

/// PUT route marker macro.
///
/// Applied to a method inside an `impl` block so that `#[rest_controller]` can detect it while
/// scanning.
///
/// Usage:
/// ```ignore
/// #[put_mapping("/students/{id}")]
/// pub async fn update_student(&self, id: i64, student: StudentDTO) -> StudentVO { }
/// ```
///
/// ---
///
/// PUT 路由标记宏。
///
/// 作用在 `impl` 块的方法上，供 `#[rest_controller]` 扫描识别。
///
/// 用法：
/// ```ignore
/// #[put_mapping("/students/{id}")]
/// pub async fn update_student(&self, id: i64, student: StudentDTO) -> StudentVO { }
/// ```
#[proc_macro_attribute]
pub fn put_mapping(_args: TokenStream, input: TokenStream) -> TokenStream {
    input
}

/// DELETE route marker macro.
///
/// Applied to a method inside an `impl` block so that `#[rest_controller]` can detect it while
/// scanning.
///
/// Usage:
/// ```ignore
/// #[delete_mapping("/students/{id}")]
/// pub async fn delete_student(&self, id: i64) -> &'static str { }
/// ```
///
/// ---
///
/// DELETE 路由标记宏。
///
/// 作用在 `impl` 块的方法上，供 `#[rest_controller]` 扫描识别。
///
/// 用法：
/// ```ignore
/// #[delete_mapping("/students/{id}")]
/// pub async fn delete_student(&self, id: i64) -> &'static str { }
/// ```
#[proc_macro_attribute]
pub fn delete_mapping(_args: TokenStream, input: TokenStream) -> TokenStream {
    input
}

/// Simplifies JSON response handling.
///
/// Automatically wraps the handler return value `T` into `Json<T>`.
///
/// Usage:
/// ```ignore
/// #[json_response]
/// async fn get_user() -> User {
///     User::new()
/// }
/// ```
///
/// ---
///
/// 简化 JSON 响应处理。
///
/// 自动将 handler 的返回值 `T` 包装为 `Json<T>`。
///
/// 用法：
/// ```ignore
/// #[json_response]
/// async fn get_user() -> User {
///     User::new()
/// }
/// ```
#[proc_macro_attribute]
pub fn json_response(args: TokenStream, input: TokenStream) -> TokenStream {
    web::json_response_macro::json_response_macro(args, input)
}

// =============================================================================
// Security 模块宏
// =============================================================================

/// Security resource marker macro.
///
/// Collects resource information (path, resource identifier, resource name, module information)
/// of free-function web endpoints at compile time.
///
/// Usage:
/// ```ignore
/// #[security(resource_id = "user:list", resource_name = "查询用户")]
/// #[get("/users")]
/// async fn list_users() { }
/// ```
///
/// ---
///
/// Security 资源标记宏。
///
/// 用于编译期收集自由函数 Web 接口的资源信息（路径、资源标识、资源名称、模块信息）。
///
/// 用法：
/// ```ignore
/// #[security(resource_id = "user:list", resource_name = "查询用户")]
/// #[get("/users")]
/// async fn list_users() { }
/// ```
#[proc_macro_attribute]
pub fn security(args: TokenStream, input: TokenStream) -> TokenStream {
    security::security_macro::security_macro(args, input)
}

/// Security controller macro.
///
/// Applied to an `impl` block (it must be outside `#[rest_controller]`), registers security
/// resource information in bulk for the methods marked with `#[security_resource]`.
///
/// Usage:
/// ```ignore
/// #[security_controller(module_id = "user", module_name = "用户管理")]
/// #[rest_controller("/api/users")]
/// impl UserController {
///     #[get_mapping("/:id")]
///     #[security_resource(resource_id = "user:detail", resource_name = "查询用户详情")]
///     async fn get_user(&self, id: i64) -> Json<User> { }
/// }
/// ```
///
/// ---
///
/// Security Controller 宏。
///
/// 作用在 `impl` 块上（必须在 `#[rest_controller]` 外层），为标记了 `#[security_resource]`
/// 的方法批量注册安全资源信息。
///
/// 用法：
/// ```ignore
/// #[security_controller(module_id = "user", module_name = "用户管理")]
/// #[rest_controller("/api/users")]
/// impl UserController {
///     #[get_mapping("/:id")]
///     #[security_resource(resource_id = "user:detail", resource_name = "查询用户详情")]
///     async fn get_user(&self, id: i64) -> Json<User> { }
/// }
/// ```
#[proc_macro_attribute]
pub fn security_controller(args: TokenStream, input: TokenStream) -> TokenStream {
    security::security_controller_macro::security_controller_macro(args, input)
}

/// Security resource marker macro.
///
/// Applied to a method inside an `impl` block; used together with `#[security_controller]`.
/// It generates no code itself and only serves as a marker from which `#[security_controller]`
/// reads the resource information.
///
/// Usage:
/// ```ignore
/// #[get_mapping("/:id")]
/// #[security_resource(resource_id = "user:detail")]
/// async fn get_user(&self, id: i64) -> Json<User> { }
/// ```
///
/// ---
///
/// Security Resource 标记宏。
///
/// 作用在 `impl` 块的方法上，配合 `#[security_controller]` 使用。
/// 本身不生成代码，仅作为标记供 `#[security_controller]` 读取资源信息。
///
/// 用法：
/// ```ignore
/// #[get_mapping("/:id")]
/// #[security_resource(resource_id = "user:detail")]
/// async fn get_user(&self, id: i64) -> Json<User> { }
/// ```
#[proc_macro_attribute]
pub fn security_resource(_args: TokenStream, input: TokenStream) -> TokenStream {
    input
}
