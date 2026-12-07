//! Core library entry point of the Web plugin.
//!
//! > **Experimental status and `unsafe` boundaries**
//! >
//! > - This is an experimental 0.x release; the public API may change in breaking ways.
//! > - Trait injection relies on the fat-pointer layout of the current Rust compiler (neither a language guarantee nor a stable ABI); run the tests before upgrading the compiler.
//! > - The restored vtable is valid only inside the current process; persisting it or passing it across processes is not allowed.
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
//! > **实验性与 unsafe 边界**
//! >
//! > - 当前为 0.x 实验性版本，公开 API 可能发生破坏性变更。
//! > - trait 注入依赖当前 Rust 的胖指针布局（非语言标准承诺，也不是稳定 ABI），升级编译器前请先运行测试。
//! > - 还原出的 vtable 仅在当前进程内有效，禁止持久化或跨进程传递。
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

// 路由注册相关
pub use router::router_factory::RouteFactory;

// Web 宏重导出（依赖方无需直接依赖 simple-starter-macro）
pub use simple_starter_macro::{
    delete, delete_mapping, get, get_mapping, json_response, post, post_mapping, put, put_mapping,
    rest_controller,
};

// 扩展注册表（供其他插件注册中间件、路由修改器）与监听器工厂扩展点
pub use web_extension::{DefaultTcpListenerFactory, TcpListenerFactory, WebExtensionRegistry};

// 错误处理与响应封装
pub use support::app_web_error::SimpleAppWebError;
pub use support::json_response::JsonResponse;
pub use support::json_response::process_data;
