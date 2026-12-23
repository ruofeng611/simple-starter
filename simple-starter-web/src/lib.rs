//! Core library entry point of the Web plugin.
//!
//! > **Experimental status**
//! >
//! > - This is an experimental 0.x release; the public API may change in breaking ways.
//!
//! This module integrates the components required by a Web service and exposes a unified API.
//!
//! # Usage
//!
//! ```no_run
//! use simple_starter_web::WebPlugin;
//!
//! simple_starter_core::Application::new()
//!     .register_plugin(WebPlugin::new())
//!     .run();
//! ```
//!
//! ---
//!
//! Web 插件核心库入口。
//!
//! > **实验性状态**
//! >
//! > - 当前为 0.x 实验性版本，公开 API 可能发生破坏性变更。
//!
//! 本模块整合了 Web 服务所需的核心组件，对外提供统一的 API。
//!
//! # 使用方式
//!
//! ```no_run
//! use simple_starter_web::WebPlugin;
//!
//! simple_starter_core::Application::new()
//!     .register_plugin(WebPlugin::new())
//!     .run();
//! ```

// 内部模块定义
mod server_builder;
mod web_extension;
mod web_plugin;

mod config {
    pub mod web_config;
}
mod router {
    pub mod router_factory;
}

mod support {
    pub mod app_web_error;
    pub mod json_response;
}

// === 公共导出 ===

// 核心插件
pub use web_plugin::WebPlugin;

// 重新导出 axum，方便下游使用，保持版本一致
pub use axum;

// Web 宏重导出（依赖方无需直接依赖 simple-starter-macro）
pub use simple_starter_macro::{
    delete, delete_mapping, get, get_mapping, json_response, post, post_mapping, put, put_mapping,
    rest_controller,
};

// 扩展注册表（供其他插件注册中间件、路由修改器）与监听器工厂扩展点
pub use web_extension::{TcpListenerFactory, WebExtensionRegistry};

// 错误处理与响应封装
pub use support::app_web_error::SimpleAppWebError;
pub use support::json_response::JsonResponse;
pub use support::json_response::process_data;

/// Macro-generated route registrations. Not part of the user-facing API.
///
/// ---
///
/// 宏生成的路由注册项，不属于面向用户的公开 API。
#[doc(hidden)]
pub mod __private {
    pub use crate::router::router_factory::RouteFactory;
}
