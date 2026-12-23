//! Module for handling unified JSON response bodies.
//!
//! Defines the standard `JsonResponse` structure and provides a macro that simplifies writing controllers.
//!
//! ---
//!
//! 统一 JSON 响应体处理模块。
//!
//! 定义了标准的 `JsonResponse` 结构，并提供了宏来简化 Controller 的编写。

use crate::SimpleAppWebError;
use serde::Serialize;
use serde_json::Value;
use simple_starter_core::tracing::{error, warn};
use std::sync::OnceLock;

/// Service name snapshot (written once by `WebPlugin` from the configuration at startup, read-only during requests)
///
/// The component container is not accessible while a request is being handled (the background task holds no container handle),
/// so the `app.name` configuration is snapshotted here during the plugin's finalize phase.
///
/// ---
///
/// 服务名快照（启动期由 WebPlugin 从配置写入一次，请求期只读）
///
/// 请求处理期无法访问组件容器（后台任务无容器句柄），
/// 故在插件 finalize 期将 `app.name` 配置快照到此。
static SERVICE_NAME: OnceLock<Option<String>> = OnceLock::new();

/// Writes the service name snapshot (called by `WebPlugin` during the finalize phase)
///
/// ---
///
/// 写入服务名快照（WebPlugin finalize 期调用）
pub(crate) fn set_service_name(name: Option<String>) {
    let _ = SERVICE_NAME.set(name);
}

/// Standardized Web API response structure
///
/// Follows the common `{ code, message, data }` format.
///
/// ---
///
/// 标准化 Web API 响应结构
///
/// 遵循 { code, message, data } 的常见格式。
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JsonResponse {
    /// Business status code
    ///
    /// ---
    ///
    /// 业务状态码
    pub code: i32,
    /// Prompt message
    ///
    /// ---
    ///
    /// 提示消息
    pub message: String,
    /// Service name (identifies the service, optional)
    ///
    /// ---
    ///
    /// 服务名称（用于服务标识，可选）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub service_name: Option<String>,
    /// Function name (used for debug tracing, optional)
    ///
    /// ---
    ///
    /// 功能名称（用于调试追踪，可选）
    #[serde(skip_serializing_if = "Option::is_none")]
    pub function_name: Option<String>,
    /// Actual business data
    ///
    /// ---
    ///
    /// 实际业务数据
    #[serde(skip_serializing_if = "Option::is_none")]
    pub data: Option<Value>,
}

impl Default for JsonResponse {
    fn default() -> Self {
        Self {
            code: 200,
            message: String::new(),
            service_name: None,
            function_name: None,
            data: None,
        }
    }
}

/// Response wrapper macro `json_response_wrap!`
///
/// Handles a `Result` automatically inside an Axum handler and produces a `JsonResponse`.
///
/// ---
///
/// 响应封装宏 `json_response_wrap!`
///
/// 用于在 Axum handler 中自动处理 `Result` 并生成 `JsonResponse`。
#[macro_export]
macro_rules! json_response_wrap {
    // 全参数模式: code, message, function_name
    (code=$code:expr, message=$msg:expr, function_name=$func_name:expr, $block:block) => {{ $crate::json_response_wrap_impl!($code, $msg, Some($func_name), $block) }};
    // 两参数模式: code, message
    (code=$code:expr, message=$msg:expr, $block:block) => {{ $crate::json_response_wrap_impl!($code, $msg, None, $block) }};
    // 两参数模式: code, function_name
    (code=$code:expr, function_name=$func_name:expr, $block:block) => {{ $crate::json_response_wrap_impl!($code, "操作成功", Some($func_name), $block) }};
    // 两参数模式: message, function_name
    (message=$msg:expr, function_name=$func_name:expr, $block:block) => {{ $crate::json_response_wrap_impl!(200, $msg, Some($func_name), $block) }};
    // 单参数模式: code
    (code=$code:expr, $block:block) => {{ $crate::json_response_wrap_impl!($code, "操作成功", None, $block) }};
    // 单参数模式: message
    (message=$msg:expr, $block:block) => {{ $crate::json_response_wrap_impl!(200, $msg, None, $block) }};
    // 单参数模式: function_name
    (function_name=$func_name:expr, $block:block) => {{ $crate::json_response_wrap_impl!(200, "操作成功", Some($func_name), $block) }};
    // 无参数模式
    ($block:block) => {{ $crate::json_response_wrap_impl!(200, "操作成功", None, $block) }};
}

/// Actual implementation of the `json_response_wrap!` macro.
///
/// This macro executes the async block and calls the `process_data` function to build the final `JsonResponse`.
///
/// # Parameters
/// - `$code`: the expected success status code.
/// - `$msg`: the expected success message.
/// - `$func_name`: the optional function name.
/// - `$block`: the code block containing the core business logic; it must return `Result<_, SimpleAppWebError>`.
///
/// ---
///
/// `json_response_wrap!` 宏的实际实现。
///
/// 此宏负责执行异步代码块，并调用 `process_data` 函数来构造最终的 `JsonResponse`。
///
/// # 参数
/// - `$code`: 期望的成功状态码。
/// - `$msg`: 期望的成功消息。
/// - `$func_name`: 可选的功能名。
/// - `$block`: 包含核心业务逻辑的代码块，必须返回 `Result<_, SimpleAppWebError>`。
#[macro_export]
macro_rules! json_response_wrap_impl {
    ($code:expr, $msg:expr, $func_name:expr, $block:block) => {{
        use $crate::SimpleAppWebError;
        use $crate::process_data;
        let result: Result<_, SimpleAppWebError> = async move $block.await;
        process_data($code, $msg, $func_name, result)
    }};
}

/// Core processing function that converts a `Result` into a `JsonResponse`.
///
/// # Flow
/// 1. **Success path (`Ok(data)`)**:
///    - Uses the provided `$code` and `$msg`.
///    - Attempts to serialize `data` into a `serde_json::Value`.
///    - If the serialized value is `Value::Null`, the `data` field is set to `None` so that `"data": null` never appears in the JSON.
/// 2. **Failure path (`Err(err)`)**:
///    - Uses the `code` and `message` carried by `err` itself.
///    - Extracts the attached error data from `err` (if any).
/// 3. **Common fields**:
///    - `service_name` and `function_name` (if present) are filled into the response.
///
/// ---
///
/// 核心处理函数，将 `Result` 转换为 `JsonResponse`。
///
/// # 流程说明
/// 1. **成功路径 (`Ok(data)`)**:
///    - 使用传入的 `$code` 和 `$msg`。
///    - 尝试将 `data` 序列化为 `serde_json::Value`。
///    - 如果序列化结果是 `Value::Null`，则 `data` 字段设为 `None`，避免在 JSON 中出现 `"data": null`。
/// 2. **失败路径 (`Err(err)`)**:
///    - 直接使用 `err` 自身携带的 `code` 和 `message`。
///    - 从 `err` 中提取附加的错误数据（如果有）。
/// 3. **通用字段**:
///    - `service_name` 和 `function_name` (如果存在) 会被填充到响应中。
pub fn process_data<T, S>(
    code: i32,
    message: S,
    function_name: Option<S>,
    result: Result<T, SimpleAppWebError>,
) -> JsonResponse
where
    T: Serialize,
    S: Into<String>,
{
    // 读取服务名快照（启动期由 WebPlugin 写入）
    let service_name: Option<String> = SERVICE_NAME.get().cloned().flatten();

    match result {
        // 业务逻辑执行成功
        Ok(data) => JsonResponse {
            code,
            message: message.into(),
            service_name,
            function_name: function_name.map(|s| s.into()),
            data: match serde_json::to_value(data) {
                Ok(Value::Null) => None,
                Ok(v) => Some(v),
                Err(e) => {
                    error!("Serialize response data failed: {:?}", e);
                    None
                }
            },
        },
        Err(err) => {
            let function_name_string = function_name.map(|s| s.into());
            // 统一记录错误日志
            if let Some(source) = &err.source {
                // 构建错误链
                let mut chain = String::new();
                let mut current: Option<&dyn std::error::Error> = Some(source.as_ref());
                while let Some(e) = current {
                    if !chain.is_empty() {
                        chain.push_str(" <- ");
                    }
                    chain.push_str(&e.to_string());
                    current = e.source();
                }

                // 记录详细错误（使用 error 级别）
                error!(
                    error_code = err.code(),
                    error_message = %err.message,
                    error_type = std::any::type_name_of_val(source.as_ref()),
                    original_error = ?source,
                    error_chain = %chain,
                    service_name = ?service_name,
                    function_name = ?function_name_string,
                    "Business logic returned an error with source"
                );
            } else {
                // 没有 source，可能是业务错误（如 400），用 warn 级别
                warn!(
                    error_code = err.code(),
                    error_message = %err.message,
                    service_name = ?service_name,
                    function_name = ?function_name_string,
                    "Business logic returned a custom error (no source)"
                );
            }

            // 返回 JSON 响应
            let SimpleAppWebError {
                code,
                message,
                data,
                ..
            } = err;
            JsonResponse {
                code,
                message,
                service_name,
                function_name: function_name_string,
                data,
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn json_response_default_supports_struct_update_syntax() {
        let resp = JsonResponse {
            code: 401,
            message: "unauthorized".to_string(),
            ..Default::default()
        };
        assert_eq!(resp.code, 401);
        assert_eq!(resp.message, "unauthorized");
        assert!(resp.service_name.is_none());
        assert!(resp.function_name.is_none());
        assert!(resp.data.is_none());
    }
}
