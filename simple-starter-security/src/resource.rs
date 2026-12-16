//! Security resource definitions.
//!
//! Provides the `ResourceEntry` struct, which statically collects the information of every web resource annotated
//! with the `#[security]` macro at compile time through `inventory`.
//!
//! ---
//!
//! 安全资源定义。
//!
//! 提供 `ResourceEntry` 结构体，用于在编译期通过 `inventory` 静态收集
//! 所有被 `#[security]` 宏标记的 Web 资源信息。

/// Resource entry.
///
/// Generated and registered at compile time by the `#[security]` macro; it contains the complete permission metadata
/// of a single web endpoint.
///
/// ---
///
/// 资源条目。
///
/// 由 `#[security]` 宏在编译期生成并注册，包含一个 Web 接口的完整权限元数据。
#[derive(Debug, Clone)]
pub struct ResourceEntry {
    /// HTTP method (uppercase, e.g. `"GET"`, `"POST"`, `"PUT"`, `"DELETE"`).
    ///
    /// ---
    ///
    /// HTTP 方法（大写，如 `"GET"`、`"POST"`、`"PUT"`、`"DELETE"`）
    pub method: &'static str,
    /// Full path pattern (e.g. `/api/users/:id`).
    ///
    /// ---
    ///
    /// 完整路径模式（如 `/api/users/:id`）
    pub path_pattern: &'static str,
    /// Resource identifier (the smallest granularity of permission checks).
    ///
    /// ---
    ///
    /// 资源标识（权限校验的最小粒度）
    pub resource_id: &'static str,
    /// Resource name (used for display).
    ///
    /// ---
    ///
    /// 资源名称（用于展示）
    pub resource_name: &'static str,
    /// Module identifier.
    ///
    /// ---
    ///
    /// 模块标识
    pub module_id: &'static str,
    /// Module name.
    ///
    /// ---
    ///
    /// 模块名称
    pub module_name: &'static str,
}

inventory::collect!(ResourceEntry);
