//! Poll-segment guard for the assembly task (the read gate of the tri-state FreezeCell)
//!
//! A `Future` wrapper precisely marks "the time slice during which the assembly task is
//! being polled":
//!
//! - on entering poll: the assembly task id is written into a thread-local slot (saved
//!   stack-style, keeping the previous value);
//! - on leaving poll (suspend/complete): the previous value is restored.
//!
//! The BUILDING branch of `FreezeCell::get` uses this to decide whether the current
//! execution flow belongs to the assembly task:
//! - the assembly task's own poll segment (including synchronous code inside the await
//!   chain) → slot has a value → allowed;
//! - other tasks' poll segments (tasks scheduled on the same thread, other threads) →
//!   slot has no value → rejected.
//!
//! Benefit: the interval in which the TLS holds a value is exactly the time slice in
//! which the assembly task has execution rights — the dynamic execution switch opens and
//! closes automatically with task scheduling: while the assembly task is suspended every
//! reader is rejected, and spawned tasks (even when scheduled on the same thread as the
//! assembly task) read an empty slot within their own poll segments.
//! This also physically rules out borrow-overlap UB: while the assembly task holds a
//! `&mut` across an await (the slot is already restored when it suspends), every
//! reader's `get` is rejected → no `&T` overlapping the `&mut` can exist.
//!
//! ---
//!
//! 装配任务 poll 段守卫（三态 FreezeCell 的读闸门）
//!
//! 以 Future 包装器精确标记「装配任务正在 poll 的时间片」：
//!
//! - 进入 poll：将装配任务 id 写入线程局部槽位（栈式保存旧值）；
//! - 离开 poll（挂起/完成）：恢复旧值。
//!
//! `FreezeCell::get` 的 BUILDING 分支据此判断「当前执行流是否属于装配任务」：
//! - 装配任务自己的 poll 段（含 await 链内同步代码）→ 有值 → 放行；
//! - 其他任务的 poll 段（同线程调度的任务、其他线程）→ 无值 → 拒绝。
//!
//! 效益：TLS 有值的区间精确等于装配任务获得执行权的时间片——动态执行
//! 开关随任务调度自动开合：装配任务挂起期间任何读者被拒绝，spawn 任务
//! （即使与装配任务同线程调度）在各自 poll 段内读到无值槽位。
//! 顺带物理排除借用重叠 UB：装配任务 hold `&mut` 跨 await 期间（挂起时
//! 槽位已恢复），任何读者的 `get` 被拒绝 → 不存在与 `&mut` 重叠的 `&T`。

use std::cell::Cell;
use std::future::Future;
use std::pin::Pin;
use std::sync::atomic::{AtomicU64, Ordering};
use std::task::{Context, Poll};

/// Assembly task id generator (starts at 1; 0 is reserved for "no assembly task")
///
/// ---
///
/// 装配任务 id 生成器（1 起始，0 保留为「无装配任务」）
static NEXT_ASSEMBLY_ID: AtomicU64 = AtomicU64::new(1);

thread_local! {
    /// Id of the assembly task currently being polled on this thread (0 = no assembly task running)
    ///
    /// ---
    ///
    /// 当前线程正在 poll 的装配任务 id（0 = 无装配任务在执行）
    static ACTIVE_ASSEMBLY: Cell<u64> = const { Cell::new(0) };
}

/// Drop guard that restores `ACTIVE_ASSEMBLY` on normal return or panic unwind
///
/// ---
///
/// 在正常返回或 panic 展开时恢复 `ACTIVE_ASSEMBLY` 的 RAII 守卫
struct ActiveAssemblyGuard(u64);

impl Drop for ActiveAssemblyGuard {
    fn drop(&mut self) {
        ACTIVE_ASSEMBLY.set(self.0);
    }
}

/// Assembly task wrapper: marks the assembly id inside the poll segment and restores it
/// on suspend/complete
///
/// ---
///
/// 装配任务包装器：poll 段内标记装配 id，挂起/完成时恢复
pub(crate) struct AssemblyTask<F> {
    /// Unique id of this assembly (assigned by the generator; under the single-instance
    /// contract it is only used as a presence marker)
    ///
    /// ---
    ///
    /// 本次装配的唯一 id（生成器分配，单实例契约下仅用于占位判断）
    id: u64,
    future: F,
}

impl<F: Future> AssemblyTask<F> {
    /// Wraps the top-level future of the assembly phase (the `block_on` future of
    /// `Application::start`)
    ///
    /// ---
    ///
    /// 包装装配期顶层 future（`Application::start` 的 block_on future）
    pub(crate) fn new(future: F) -> Self {
        AssemblyTask {
            id: NEXT_ASSEMBLY_ID.fetch_add(1, Ordering::Relaxed),
            future,
        }
    }
}

impl<F: Future> Future for AssemblyTask<F> {
    type Output = F::Output;

    fn poll(self: Pin<&mut Self>, cx: &mut Context<'_>) -> Poll<Self::Output> {
        // SAFETY: 外层 AssemblyTask 已被 pin（block_on 内部处理），
        // poll 期间 `self.future` 地址不变——标准 pin 投影
        let this = unsafe { self.get_unchecked_mut() };
        // 进入装配任务 poll 段：栈式写入（保存旧值，支持嵌套与顺序多实例），
        // 借助 Drop 守卫保证即使 future::poll panic 也能恢复旧值
        let _guard = ActiveAssemblyGuard(ACTIVE_ASSEMBLY.replace(this.id));
        // SAFETY: 同上，future 在 poll 期间不被移动
        unsafe { Pin::new_unchecked(&mut this.future) }.poll(cx)
    }
}

/// Returns whether the current execution flow is inside the assembly task's poll segment
///
/// The BUILDING branch of `FreezeCell::get` decides through this: the assembly task
/// itself may read data that is not finalized yet, while every other execution flow
/// (external threads / other tasks scheduled on the same thread) fails safely with
/// `None`.
///
/// ---
///
/// 当前执行流是否处于装配任务的 poll 段
///
/// `FreezeCell::get` 的 BUILDING 分支经此判断：装配任务自身可读未定型数据，
/// 其余执行流（外部线程 / 同线程调度的其他任务）返回 `None` 安全失败。
pub(crate) fn current_is_assembly() -> bool {
    ACTIVE_ASSEMBLY.with(|v| v.get() != 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::panic::{AssertUnwindSafe, catch_unwind};
    use std::task::{Context, Waker};

    #[test]
    fn restores_tls_slot_when_future_panics() {
        let mut task = Box::pin(AssemblyTask::new(async {
            assert!(current_is_assembly());
            panic!("boom during poll");
        }));

        let result = catch_unwind(AssertUnwindSafe(|| {
            let mut cx = Context::from_waker(Waker::noop());
            let _ = task.as_mut().poll(&mut cx);
        }));

        assert!(result.is_err());
        assert!(!current_is_assembly());
    }
}
