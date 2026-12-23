//! Definition of the Web plugin extension points.
//!
//! Provides `WebExtensionRegistry`, which collects the router modifiers,
//! middleware and custom listeners registered by other plugins and consumes them uniformly before the Web service starts.
//!
//! The registry is placed into the application context through `Application::insert_extension`,
//! which enables decoupled collaboration between plugins.
//!
//! ---
//!
//! Web 插件扩展点定义。
//!
//! 提供 `WebExtensionRegistry`，用于收集其他插件注册的路由修改器、
//! 中间件和自定义监听器，在 Web 服务启动前统一消费。
//!
//! 该注册表通过 `Application::insert_extension` 放入应用上下文，
//! 实现插件间的解耦协作。

use axum::Router;
use simple_starter_core::Injectable;
use simple_starter_core::anyhow;
use std::net::SocketAddr;
use std::sync::Arc;
use tokio::net::TcpListener;

/// Type alias for a router modifier.
///
/// Invoked after all routes have been merged and before `base_path` is applied.
///
/// ---
///
/// 路由修改器类型别名。
///
/// 在所有路由合并完成后、`base_path` 应用前调用。
type RouterModifier = Box<dyn FnOnce(Router) -> Router + Send>;

/// Type alias for a middleware applier.
///
/// Applies a `tower::Layer` to the Router through a closure, avoiding the generic type-erasure problem of `Layer`.
///
/// ---
///
/// 中间件应用器类型别名。
///
/// 通过闭包将 `tower::Layer` 应用到 Router，规避 Layer 泛型类型擦除问题。
type MiddlewareApplier = Box<dyn FnOnce(Router) -> Router + Send>;

/// TCP listener factory.
///
/// Responsible for building a `TcpListener` from the configured host and port. The configured values are passed as-is
/// (including host names and port `0`); custom implementations can resolve host names, assign an ephemeral port, or
/// provide TLS/HTTPS or Unix Domain Socket support (which automatically overrides the default implementation).
/// The default implementation parses the configured `host:port` as a socket address and binds directly. After binding,
/// the server logs the actual local address from `TcpListener::local_addr()`.
///
/// # Usage
/// Implement this trait and register the implementation as a component to override the default implementation automatically (the default implementation uses conditional registration and steps aside once a user implementation is provided):
///
/// ```no_run
/// use async_trait::async_trait;
/// use simple_starter_core::{component, injectable};
/// use simple_starter_web::TcpListenerFactory;
/// use tokio::net::TcpListener;
///
/// #[component]
/// pub struct TlsListenerFactory;
///
/// #[injectable]
/// #[async_trait]
/// impl TcpListenerFactory for TlsListenerFactory {
///     async fn bind(&self, host: &str, port: u16) -> simple_starter_core::anyhow::Result<TcpListener> {
///         // Build the TLS / UDS listener here
///         todo!()
///     }
/// }
/// ```
///
/// ---
///
/// TCP 监听器工厂。
///
/// 负责将配置的监听主机与端口构建为 `TcpListener`。配置值原样传入
/// （包括主机名与端口 `0`）；自定义实现可解析主机名、分配临时端口，或提供 TLS/HTTPS、
/// Unix Domain Socket 支持（自动覆盖默认实现）。默认实现按 `host:port` 解析为套接字地址后直连绑定。
/// 绑定完成后，服务端使用 `TcpListener::local_addr()` 记录实际监听地址。
///
/// # 使用方式
/// 实现本 trait 并注册为组件，即可自动覆盖默认实现（默认实现带条件注册，用户提供实现时自动退位）：
///
/// ```no_run
/// use async_trait::async_trait;
/// use simple_starter_core::{component, injectable};
/// use simple_starter_web::TcpListenerFactory;
/// use tokio::net::TcpListener;
///
/// #[component]
/// pub struct TlsListenerFactory;
///
/// #[injectable]
/// #[async_trait]
/// impl TcpListenerFactory for TlsListenerFactory {
///     async fn bind(&self, host: &str, port: u16) -> simple_starter_core::anyhow::Result<TcpListener> {
///         // 在此构建 TLS / UDS 监听器
///         todo!()
///     }
/// }
/// ```
#[async_trait::async_trait]
pub trait TcpListenerFactory: Injectable {
    /// Builds the listener for the configured host and port (passed as-is; port `0` leaves port
    /// selection to the implementation or OS).
    ///
    /// ---
    ///
    /// 按配置的主机与端口构建监听器（原样传入；端口 `0` 由实现或操作系统选择端口）。
    async fn bind(&self, host: &str, port: u16) -> anyhow::Result<TcpListener>;
}

/// Default TCP listener factory.
///
/// Binds a TCP listener directly from the configured `host:port` socket address. Participates in component assembly
/// through conditional registration: when the user provides
/// no [`TcpListenerFactory`] implementation this default implementation is registered; otherwise it steps aside in favor of the user implementation.
///
/// ---
///
/// 默认 TCP 监听器工厂。
///
/// 按配置的 `host:port` 套接字地址直接绑定 TCP 监听。以条件注册方式参与组件装配：当用户未提供任何
/// [`TcpListenerFactory`] 实现时注册本默认实现，否则自动退位让位给用户实现。
#[simple_starter_macro::component(condition = simple_starter_core::ComponentCondition::on_missing_trait::<dyn TcpListenerFactory>())]
pub(crate) struct DefaultTcpListenerFactory;

#[simple_starter_macro::injectable]
#[async_trait::async_trait]
impl TcpListenerFactory for DefaultTcpListenerFactory {
    async fn bind(&self, host: &str, port: u16) -> anyhow::Result<TcpListener> {
        let addr: SocketAddr = format!("{}:{}", host, port).parse().map_err(|e| {
            anyhow::anyhow!("Invalid host:port configuration: {}:{} ({})", host, port, e)
        })?;
        TcpListener::bind(&addr)
            .await
            .map_err(|e| anyhow::anyhow!("Failed to bind TCP listener: {}", e))
    }
}

/// Web extension registry.
///
/// Holds every extension item registered from the outside and is consumed uniformly by `WebPlugin` before the Web service starts.
///
/// ---
///
/// Web 扩展注册表。
///
/// 持有所有由外部注册的扩展项，在 Web 服务启动前由 WebPlugin 统一消费。
pub struct WebExtensionRegistry {
    router_modifiers: Vec<RouterModifier>,
    middleware_appliers: Vec<MiddlewareApplier>,
    listener_factory: Option<Arc<dyn TcpListenerFactory>>,
    /// Service scheme prefix, used for log output (for example, "http", "https")
    ///
    /// ---
    ///
    /// 服务协议前缀，用于日志输出（如 "http"、"https"）
    server_scheme: String,
}

impl WebExtensionRegistry {
    pub(crate) fn new() -> Self {
        Self {
            router_modifiers: Vec::new(),
            middleware_appliers: Vec::new(),
            listener_factory: None,
            server_scheme: "http".to_string(),
        }
    }

    /// Sets the service scheme prefix.
    ///
    /// Defaults to `"http"`; when TLS/HTTPS is enabled it is recommended to set it to `"https"`.
    ///
    /// ---
    ///
    /// 设置服务协议前缀。
    ///
    /// 默认值为 `"http"`，若启用了 TLS/HTTPS，建议设置为 `"https"`。
    pub fn set_server_scheme(&mut self, scheme: impl Into<String>) {
        self.server_scheme = scheme.into();
    }

    pub(crate) fn server_scheme(&self) -> &str {
        &self.server_scheme
    }

    /// Registers a router modifier.
    ///
    /// The modifier is invoked after all routes have been merged and before `base_path` is applied.
    ///
    /// # Usage
    /// Typically called during the `assemble` phase of a custom plugin, after obtaining the registry from the application context:
    ///
    /// ```no_run
    /// use simple_starter_core::AppContext;
    /// use simple_starter_web::WebExtensionRegistry;
    ///
    /// fn add_fallback(ctx: &mut AppContext) {
    ///     if let Some(registry) = ctx.get_extension_mut::<WebExtensionRegistry>() {
    ///         registry.add_router_modifier(|router| router);
    ///     }
    /// }
    /// ```
    ///
    /// ---
    ///
    /// 注册一个路由修改器。
    ///
    /// 修改器会在所有路由合并完成后、`base_path` 应用前调用。
    ///
    /// # 使用方式
    /// 通常在自定义插件的 `assemble` 阶段通过应用上下文获取注册表后调用：
    ///
    /// ```no_run
    /// use simple_starter_core::AppContext;
    /// use simple_starter_web::WebExtensionRegistry;
    ///
    /// fn add_fallback(ctx: &mut AppContext) {
    ///     if let Some(registry) = ctx.get_extension_mut::<WebExtensionRegistry>() {
    ///         registry.add_router_modifier(|router| router);
    ///     }
    /// }
    /// ```
    pub fn add_router_modifier<F>(&mut self, modifier: F)
    where
        F: FnOnce(Router) -> Router + Send + 'static,
    {
        self.router_modifiers.push(Box::new(modifier));
    }

    /// Registers a middleware applier.
    ///
    /// The applier runs after `base_path` has been applied and before the framework's own `TraceLayer`.
    ///
    /// # Usage
    /// Typically called during the `assemble` phase of a custom plugin, after obtaining the registry from the application context:
    ///
    /// ```no_run
    /// use simple_starter_core::AppContext;
    /// use simple_starter_web::WebExtensionRegistry;
    /// use tower_http::trace::TraceLayer;
    ///
    /// fn add_trace_layer(ctx: &mut AppContext) {
    ///     if let Some(registry) = ctx.get_extension_mut::<WebExtensionRegistry>() {
    ///         registry.add_middleware(|router| router.layer(TraceLayer::new_for_http()));
    ///     }
    /// }
    /// ```
    ///
    /// ---
    ///
    /// 注册一个中间件应用器。
    ///
    /// 应用器会在 `base_path` 应用之后、框架自带的 `TraceLayer` 之前执行。
    ///
    /// # 使用方式
    /// 通常在自定义插件的 `assemble` 阶段通过应用上下文获取注册表后调用：
    ///
    /// ```no_run
    /// use simple_starter_core::AppContext;
    /// use simple_starter_web::WebExtensionRegistry;
    /// use tower_http::trace::TraceLayer;
    ///
    /// fn add_trace_layer(ctx: &mut AppContext) {
    ///     if let Some(registry) = ctx.get_extension_mut::<WebExtensionRegistry>() {
    ///         registry.add_middleware(|router| router.layer(TraceLayer::new_for_http()));
    ///     }
    /// }
    /// ```
    pub fn add_middleware<F>(&mut self, applier: F)
    where
        F: FnOnce(Router) -> Router + Send + 'static,
    {
        self.middleware_appliers.push(Box::new(applier));
    }

    /// Injects the listener factory component.
    ///
    /// Injected by `WebPlugin::finalize` after obtaining it from the component repository (the default implementation or a user override).
    ///
    /// ---
    ///
    /// 注入监听器工厂组件。
    ///
    /// 由 `WebPlugin::finalize` 从组件仓库获取后注入（默认实现或用户覆盖）。
    pub(crate) fn set_listener_factory(&mut self, factory: Arc<dyn TcpListenerFactory>) {
        self.listener_factory = Some(factory);
    }

    pub(crate) fn take_router_modifiers(&mut self) -> Vec<RouterModifier> {
        std::mem::take(&mut self.router_modifiers)
    }

    pub(crate) fn take_middleware_appliers(&mut self) -> Vec<MiddlewareApplier> {
        std::mem::take(&mut self.middleware_appliers)
    }

    pub(crate) fn take_listener_factory(&mut self) -> Arc<dyn TcpListenerFactory> {
        self.listener_factory
            .take()
            .expect("TcpListenerFactory must be injected before taking it")
    }
}

impl Default for WebExtensionRegistry {
    fn default() -> Self {
        Self::new()
    }
}
