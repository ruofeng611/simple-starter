//! Typed method-level advice that receives the argument tuple and typed result.
//!
//! ---
//!
//! 可接收参数元组与强类型返回值的强类型方法级通知。

use crate::MethodContext;
use async_trait::async_trait;
use std::any::Any;
use std::fmt::Debug;
use std::future::Future;

/// Typed method-level advice
///
/// Implementations are ordinary components (`#[component]`). The proxy resolves them by concrete
/// type and calls `around` with the owned argument tuple and a one-shot `next` function. Advice may
/// inspect or modify the arguments, invoke `next`, and inspect or modify the typed result.
///
/// ---
///
/// 强类型方法级通知
///
/// 实现是普通组件（`#[component]`）。代理按具体类型解析，并把 owned 参数元组和一次性 `next`
/// 函数传给 `around`。advice 可以观察/修改参数，调用 `next`，再观察/修改强类型返回值。
#[async_trait]
pub trait Around: Send + Sync + 'static {
    /// Runs around one method call
    ///
    /// `A` is the tuple of the original arguments (all `Clone + Debug + Send + Sync + 'static`),
    /// `R` is the original result type (`Debug + Send + 'static`). `next` is called at most once.
    ///
    /// ---
    ///
    /// 环绕一次方法调用
    ///
    /// `A` 是原方法的参数元组（要求 `Clone + Debug + Send + Sync + 'static`），`R` 是原返回类型
    /// （要求 `Debug + Send + 'static`）。`next` 至多调用一次。
    async fn around<A, R, F, Fut>(
        &self,
        ctx: &MethodContext<'_>,
        args: A,
        next: F,
    ) -> anyhow::Result<R>
    where
        A: Debug + Clone + Send + Sync + Any,
        R: Debug + Send + Any,
        F: FnOnce(A) -> Fut + Send,
        Fut: Future<Output = anyhow::Result<R>> + Send;
}
