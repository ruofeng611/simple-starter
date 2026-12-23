//! Definition of the Web service configuration structures.
//!
//! Parses the `web` node from the TOML configuration file to control server binding, threading, logging, and other behavior.
//!
//! ---
//!
//! Web 服务配置结构定义。
//!
//! 从 TOML 配置文件中解析 `web` 节点，控制服务器绑定、线程、日志等行为。

use serde::Deserialize;

/// Runtime configuration of the Web service.
///
/// Corresponds to the `[web]` node in the configuration file.
///
/// ---
///
/// Web 服务运行时配置。
///
/// 对应配置文件中的 `[web]` 节点。
#[derive(Deserialize, Debug)]
pub(crate) struct WebConfig {
    /// Listening port (for example, 8080; 0 lets the listener factory or OS choose an ephemeral
    /// port)
    ///
    /// ---
    ///
    /// 监听端口（例如 8080；0 表示由监听器工厂或操作系统分配临时端口）
    pub port: u16,
    /// Binding address (for example, "0.0.0.0" or "127.0.0.1"), passed as-is to
    /// `TcpListenerFactory` (custom implementations may resolve host names)
    ///
    /// ---
    ///
    /// 绑定地址（例如 "0.0.0.0" 或 "127.0.0.1"），原样传给 `TcpListenerFactory`
    /// （自定义实现可解析主机名）
    pub binding: String,
    /// Global API path prefix (for example, "/api").
    /// When non-empty, every route is mounted under this path; defaults to an empty string in the
    /// plugin default configuration.
    ///
    /// ---
    ///
    /// 全局 API 路径前缀（例如 "/api"）。
    /// 非空时所有路由都会挂载到此路径下；插件默认配置中缺省为空字符串。
    pub base_path: String,
    /// HTTP log configuration: whether to record request/response headers in trace logs.
    ///
    /// ---
    ///
    /// HTTP 日志配置：是否在 Trace 日志中记录请求/响应头。
    pub log_include_headers: bool,
}
