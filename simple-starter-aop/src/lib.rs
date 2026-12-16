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
//! Module layout:
//! - [`typed`]: strong-typed advice protocol (`Around`) with argument/result access;
//! - [`simple`]: lightweight `SimpleAspect` (`before`/`after`) without argument/result access;
//! - [`MethodContext`]: shared call identity;
//! - [`ProxyProcessor`] / [`AspectRegistration`] / [`resolve_advice`]: shared proxy infrastructure.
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
//! 模块划分：
//! - [`typed`]：强类型通知协议（`Around`），可读取/修改参数与返回值；
//! - [`simple`]：不访问参数/返回值的轻量 `SimpleAspect`（`before`/`after`）；
//! - [`MethodContext`]：共用调用标识；
//! - [`ProxyProcessor`] / [`AspectRegistration`] / [`resolve_advice`]：共用代理基础设施。

mod context;
mod plugin;
mod proxy;
mod registration;

/// Typed method-level advice protocol.
///
/// ---
///
/// 强类型方法级通知协议。
pub mod typed;

/// Lightweight aspects that do not need argument/result access (`SimpleAspect`).
///
/// ---
///
/// 不需要参数/返回值访问的轻量切面（`SimpleAspect`）。
pub mod simple;

pub use context::MethodContext;
pub use plugin::AopPlugin;
pub use proxy::ProxyProcessor;
pub use registration::{AspectRegistration, AspectWrapFn, resolve_advice};
pub use simple::{SimpleAspect, run_simple};
pub use typed::Around;

/// Wrapper around `inventory::submit!` that isolates consumers from dependency-internal
/// `unexpected_cfgs` diagnostics in the macro expansion.
///
/// ---
///
/// 对 `inventory::submit!` 的包装，隔离依赖宏展开中与使用方无关的 `unexpected_cfgs` 诊断。
#[macro_export]
macro_rules! submit {
    ($($value:tt)*) => {
        #[allow(unexpected_cfgs)]
        const _: () = {
            $crate::__inventory_submit! { $($value)* }
        };
    };
}

#[doc(hidden)]
pub use inventory::submit as __inventory_submit;
pub use simple_starter_macro::{advise, aspect};
