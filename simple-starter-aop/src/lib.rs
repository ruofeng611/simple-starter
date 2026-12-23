//! # simple-starter-aop
//!
//! Method-level AOP plugin for simple-starter: typed aspects that receive the original argument
//! tuple and typed result, lightweight `before`/`after` aspects, plus the `#[aspect]` / `#[advise]`
//! macros.
//!
//! Usage requires registering [`AopPlugin`] on the application:
//!
//! ```ignore
//! Application::new()
//!     .register_plugin(simple_starter_aop::AopPlugin::new())
//!     .run();
//! ```
//!
//! - [`AopPlugin`]: plugin registration;
//! - [`aspect`] / [`advise`]: macros for generating proxy implementations and selecting advice;
//! - [`Around`]: strong-typed advice protocol with argument/result access;
//! - [`SimpleAspect`]: lightweight `before`/`after` aspects without argument/result access;
//! - [`MethodContext`]: shared call identity.
//!
//! ---
//!
//! # simple-starter-aop
//!
//! simple-starter 的方法级 AOP 插件：可读取原参数元组与强类型返回值的切面、轻量 `before`/`after`
//! 切面，以及 `#[aspect]` / `#[advise]` 宏。
//!
//! 使用时需要在应用上注册 [`AopPlugin`]：
//!
//! ```ignore
//! Application::new()
//!     .register_plugin(simple_starter_aop::AopPlugin::new())
//!     .run();
//! ```
//!
//! 主要接口：
//! - [`AopPlugin`]：插件注册；
//! - [`aspect`] / [`advise`]：生成代理实现与选择切面的宏；
//! - [`Around`]：可读取/修改参数与返回值的强类型通知协议；
//! - [`SimpleAspect`]：不访问参数/返回值的轻量 `before`/`after` 切面；
//! - [`MethodContext`]：共用调用标识。

mod context;
mod plugin;
mod proxy;
mod registration;
mod simple;
mod typed;

pub use context::MethodContext;
pub use plugin::AopPlugin;
pub use simple::SimpleAspect;
pub use typed::Around;

pub use simple_starter_macro::{advise, aspect};

/// Macro-generated proxy plumbing. Not part of the user-facing API.
///
/// ---
///
/// 宏生成的代理基础设施，不属于面向用户的公开 API。
#[doc(hidden)]
pub mod __private {
    pub use crate::proxy::ProxyProcessor;
    pub use crate::registration::{AspectRegistration, AspectWrapFn, resolve_advice};
    pub use crate::simple::run_simple;
}
