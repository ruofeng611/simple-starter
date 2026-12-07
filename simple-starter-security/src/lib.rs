//! The Simple Starter Security module.
//!
//! > **Experimental status and unsafe boundaries**
//! >
//! > - This is an experimental 0.x release; the public API may change in breaking ways.
//! > - Trait injection relies on the current Rust fat-pointer layout (not a language guarantee, nor a stable ABI); run the test suite before upgrading the compiler.
//! > - The recovered vtable is valid only inside the current process; never persist it or pass it across processes.
//!
//! Provides security capabilities such as compile-time resource collection, a runtime whitelist, user authentication
//! and permission checks.
//!
//! # Usage
//!
//! ```no_run
//! use simple_starter_security::SecurityPlugin;
//! use simple_starter_web::WebPlugin;
//!
//! simple_starter_core::Application::new()
//!     .register_plugin(WebPlugin::new())
//!     .register_plugin(SecurityPlugin::new())
//!     .run();
//! ```
//!
//! ---
//!
//! Simple Starter Security 模块。
//!
//! > **实验性与 unsafe 边界**
//! >
//! > - 当前为 0.x 实验性版本，公开 API 可能发生破坏性变更。
//! > - trait 注入依赖当前 Rust 的胖指针布局（非语言标准承诺，也不是稳定 ABI），升级编译器前请先运行测试。
//! > - 还原出的 vtable 仅在当前进程内有效，禁止持久化或跨进程传递。
//!
//! 提供编译期资源收集、运行时白名单、用户认证、权限校验等安全能力。
//!
//! # 使用方式
//!
//! ```no_run
//! use simple_starter_security::SecurityPlugin;
//! use simple_starter_web::WebPlugin;
//!
//! simple_starter_core::Application::new()
//!     .register_plugin(WebPlugin::new())
//!     .register_plugin(SecurityPlugin::new())
//!     .run();
//! ```

mod auth_middleware;
mod resource;
mod security_plugin;
mod whitelist;

// 公共导出
pub use auth_middleware::{
    PermissionChecker, SecurityError, SecurityErrorHandler, UserContext, UserInfoProvider,
};
// Security 宏重导出（依赖方无需直接依赖 simple-starter-macro）
pub use resource::ResourceEntry;
pub use security_plugin::{BasePathProvider, SecurityPlugin};
pub use simple_starter_macro::{security, security_controller, security_resource};
