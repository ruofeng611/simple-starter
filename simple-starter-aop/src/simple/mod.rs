//! Lightweight aspects that do not need argument or result access.
//!
//! These aspects only receive the call context and the failure error (if any). Method arguments
//! and successful results are not boxed, cloned or inspected, so no extra bounds are required on
//! them.
//!
//! ---
//!
//! 不需要读取参数与返回值的轻量切面。
//!
//! 切面只接收调用上下文与失败错误（如果有）；方法参数与成功返回值不做装箱、克隆或检查，
//! 因此不需要额外类型约束。

use crate::MethodContext;
use async_trait::async_trait;
use std::future::Future;

/// Lightweight method-level advice (object-safe before/after hooks)
///
/// Implementations are ordinary components (`#[component]`); the proxy resolves them by concrete
/// type. `before` runs in declaration order, `after` runs in reverse order with the failure error
/// (`None` on success).
///
/// ---
///
/// 轻量方法级通知（对象安全的 before/after 钩子）
///
/// 实现是普通组件（`#[component]`），代理按具体类型解析。`before` 按声明顺序执行，
/// `after` 逆序执行并接收失败错误（成功时为 `None`）。
#[async_trait]
pub trait SimpleAspect: Send + Sync + 'static {
    /// Runs before the target method
    ///
    /// ---
    ///
    /// 在目标方法之前执行
    async fn before(&self, _ctx: &MethodContext<'_>) -> anyhow::Result<()> {
        Ok(())
    }

    /// Runs after the target method (`error` is `Some` when the call failed)
    ///
    /// The error is borrowed (no clone); use `to_string()`, `chain()` or `downcast_ref::<T>()`.
    ///
    /// ---
    ///
    /// 在目标方法之后执行（调用失败时 `error` 为 `Some`）
    ///
    /// 错误以借用传入（不克隆）；可调用 `to_string()`、`chain()` 或 `downcast_ref::<T>()`。
    async fn after(
        &self,
        _ctx: &MethodContext<'_>,
        _error: Option<&anyhow::Error>,
    ) -> anyhow::Result<()> {
        Ok(())
    }
}

/// Runs a lightweight aspect chain around one method call
///
/// `before` hooks run in order; if one fails, already-entered `after` hooks run in reverse with
/// that error and the original error is returned. `after` hooks run in reverse order with
/// `None` on success or `Some(&error)` on failure. If the method succeeded but an `after` hook
/// failed, that error is returned; if the method failed, its error takes precedence and the
/// `after` failure is logged.
///
/// ---
///
/// 环绕一次方法调用执行轻量通知链
///
/// `before` 按序执行；某个失败时，已进入的 `after` 逆序以该错误补偿并返回原错误。`after`
/// 逆序执行，成功时传入 `None`、失败时传入 `Some(&error)`。方法成功但 `after` 失败时返回
/// `after` 错误；方法失败时以方法错误为准，`after` 错误记入日志。
pub async fn run_simple<R, F, Fut>(
    aspects: &[&dyn SimpleAspect],
    ctx: &MethodContext<'_>,
    next: F,
) -> anyhow::Result<R>
where
    F: FnOnce() -> Fut,
    Fut: Future<Output = anyhow::Result<R>>,
{
    for (index, aspect) in aspects.iter().enumerate() {
        if let Err(error) = aspect.before(ctx).await {
            for previous in aspects[..index].iter().rev() {
                if let Err(after_error) = previous.after(ctx, Some(&error)).await {
                    tracing::error!(
                        "[aop] {}::{} after hook failed during before-failure compensation: {after_error:#}",
                        ctx.component,
                        ctx.method
                    );
                }
            }
            return Err(error);
        }
    }

    let outcome = next().await;
    let mut after_error = None;
    for aspect in aspects.iter().rev() {
        if let Err(error) = aspect.after(ctx, outcome.as_ref().err()).await {
            if after_error.is_none() {
                after_error = Some(error);
            } else {
                tracing::error!(
                    "[aop] {}::{} additional after hook failure: {error:#}",
                    ctx.component,
                    ctx.method
                );
            }
        }
    }

    match (outcome, after_error) {
        (Ok(value), None) => Ok(value),
        (Ok(_), Some(error)) => Err(error),
        (Err(error), Some(after_error)) => {
            tracing::error!(
                "[aop] {}::{} failed and an after hook also failed: {after_error:#}",
                ctx.component,
                ctx.method
            );
            Err(error)
        }
        (Err(error), None) => Err(error),
    }
}
