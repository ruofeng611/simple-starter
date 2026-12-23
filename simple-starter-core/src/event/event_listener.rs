//! Event listeners: the generic listener trait, the internal uniform-dispatch trait
//! and the type bridging adapter.
//!
//! ---
//!
//! 事件监听器：泛型监听 trait + 内部统一分派 trait + 类型桥接适配器。

use crate::BoxFuture;
use crate::event::app_event::AppEvent;
use async_trait::async_trait;
use std::any::{Any, TypeId};
use std::sync::Arc;

/// Typed listener trait implemented by user code.
///
/// A component implementing this trait is registered through the
/// `#[event_listener]` macro, after which the publisher collects it
/// automatically during the container-ready batch (`after_all_ready`)
/// (no manual registration needed).
///
/// ---
///
/// 用户实现的类型化监听器 trait。
///
/// 实现此 trait 的组件配合 `#[event_listener]` 宏注册后，
/// 发布器在容器就绪批次（`after_all_ready`）自动收集（无需手动注册）。
#[async_trait]
pub trait EventListener<E: AppEvent>: Any + Send + Sync {
    /// Handles an event.
    ///
    /// ---
    ///
    /// 处理事件。
    async fn on_event(&self, event: &E) -> anyhow::Result<()>;
}

/// Internal uniform-dispatch trait (non-generic, erasable).
///
/// The publisher stores all listeners uniformly as `Box<dyn AnyEventListener>`
/// (the index holds them inside a snapshot `Arc`), buckets them by the event type
/// `TypeId`, and restores the concrete event when dispatching.
///
/// ---
///
/// 内部统一分派 trait（非泛型，可擦除）。
///
/// 发布器以 `Box<dyn AnyEventListener>` 统一存储全部监听器（外层索引位于快照
/// `Arc` 内），按事件类型 `TypeId` 分桶后在分派时还原为具体事件。
pub trait AnyEventListener: Any + Send + Sync {
    /// Returns the concrete type of the listened event (the publisher's bucket index key).
    ///
    /// ---
    ///
    /// 返回所监听事件的具体类型（发布器分桶索引键）。
    fn event_type_id(&self) -> TypeId;

    /// Handles an event in type-erased form.
    ///
    /// ---
    ///
    /// 以类型擦除形式处理事件。
    fn on_event_any<'a>(&'a self, event: &'a (dyn Any + Sync))
    -> BoxFuture<'a, anyhow::Result<()>>;
}

/// Bridging adapter from a generic listener to the uniform-dispatch interface.
///
/// Constructed by the adapter generated from the `#[event_listener]` macro: it
/// holds an `Arc<dyn EventListener<E>>` (the strong reference to the component
/// instance) and is stored by the publisher as a `Box<dyn AnyEventListener>`.
///
/// ---
///
/// 泛型监听器到统一分派接口的桥接适配器。
///
/// 由 `#[event_listener]` 宏生成的 adapter 构造，内部持有
/// `Arc<dyn EventListener<E>>`（组件实例的强引用），由发布器以
/// `Box<dyn AnyEventListener>` 形式存储。
pub struct TypedListenerAdapter<E: AppEvent> {
    pub inner: Arc<dyn EventListener<E>>,
}

impl<E: AppEvent> AnyEventListener for TypedListenerAdapter<E> {
    fn event_type_id(&self) -> TypeId {
        TypeId::of::<E>()
    }

    fn on_event_any<'a>(
        &'a self,
        event: &'a (dyn Any + Sync),
    ) -> BoxFuture<'a, anyhow::Result<()>> {
        Box::pin(async move {
            let typed = (event as &dyn Any).downcast_ref::<E>().ok_or_else(|| {
                anyhow::anyhow!(
                    "Event type mismatch: expected '{}'",
                    std::any::type_name::<E>()
                )
            })?;
            self.inner.on_event(typed).await
        })
    }
}
