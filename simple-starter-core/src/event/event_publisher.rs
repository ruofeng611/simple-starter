//! Event publisher: the trait and its default implementation (built into the
//! framework, registered conditionally).
//!
//! ---
//!
//! 事件发布器：trait + 默认实现（框架内置，条件注册）。

use crate::event::app_event::{AppEvent, EventListenerRegistration};
use crate::event::event_listener::AnyEventListener;
use crate::model::component::ComponentContainer;
use crate::model::component::ComponentLifecycle;
use crate::model::component::Injectable;
use crate::utils::freeze_cell::FreezeCell;
use crate::{component, injectable, lifecycle};
use async_trait::async_trait;
use std::any::{Any, TypeId};
use std::collections::HashMap;
use std::sync::Arc;

/// Event publisher trait.
///
/// Components obtain it by injection via `#[inject] Arc<dyn EventPublisher>`.
/// It must explicitly extend `Injectable` (a framework constraint: the
/// super trait of injectable traits).
///
/// The core method stays dyn-compatible (no generic parameters) so that the
/// vtable of `dyn EventPublisher` can be generated; typed convenience methods
/// are provided by [`EventPublisherExt`].
///
/// ---
///
/// 事件发布器 trait。
///
/// 组件通过 `#[inject] Arc<dyn EventPublisher>` 注入使用。
/// 必须显式继承 `Injectable`（框架约束：可注入 trait 的 super_trait）。
///
/// 核心方法保持 dyn 兼容（无泛型参数），以便生成 `dyn EventPublisher` 的 vtable；
/// 类型化便捷方法见 [`EventPublisherExt`]。
#[async_trait]
pub trait EventPublisher: Injectable {
    /// Publishes an event: synchronously broadcasts it to every listener of that event type.
    ///
    /// Receives a borrowed type-erased `&dyn AppEvent` and dispatches it by the
    /// `type_id` of the concrete event type. Listeners receive a reference for the
    /// duration of the call, so the publisher does not need an owned `Arc`. A failure
    /// in a single listener is only logged and does not interrupt the broadcast.
    ///
    /// ---
    ///
    /// 发布事件：同步广播给该事件类型的所有监听器。
    ///
    /// 接收类型擦除后的借用 `&dyn AppEvent`，按具体事件类型的 `type_id`
    /// 分桶分派。监听器只在调用期间借用事件，因此发布器不需要持有 `Arc`。
    /// 单个监听器失败仅记录日志，不中断广播。
    async fn publish(&self, event: &dyn AppEvent) -> anyhow::Result<()>;
}

/// Typed convenience extension of [`EventPublisher`].
///
/// Generic methods cannot live on `EventPublisher` itself: they would break
/// dyn compatibility and make the vtable of `dyn EventPublisher` impossible to
/// generate. They are therefore provided by an extension trait, and a blanket
/// impl makes them available to all implementors.
///
/// ---
///
/// [`EventPublisher`] 的类型化便捷扩展。
///
/// 泛型方法不能定义在 `EventPublisher` 上：会破坏 dyn 兼容性，
/// 无法生成 `dyn EventPublisher` 的 vtable。因此以扩展 trait 提供，
/// blanket impl 对所有实现者生效。
#[async_trait]
pub trait EventPublisherExt: EventPublisher {
    /// Publishes the concrete event `E` (borrowed as `&dyn AppEvent` for dispatch).
    ///
    /// ---
    ///
    /// 发布具体事件 `E`（以 `&dyn AppEvent` 借用分派）。
    async fn publish_event<E: AppEvent>(&self, event: &E) -> anyhow::Result<()> {
        self.publish(event).await
    }
}

impl<T: EventPublisher + ?Sized> EventPublisherExt for T {}

/// Default event publisher.
///
/// Conditional registration: this default implementation is registered only when
/// the user provides no [`EventPublisher`] implementation; otherwise it steps
/// aside automatically in favor of the user implementation (the
/// `on_missing_trait` semantics).
///
/// The component name is explicitly set to `defaultEventPublisher` (instead of the
/// struct's default name), following the naming constraint for plugin default
/// implementations so that it never collides at registration time with a
/// user-defined struct of the same name.
///
/// The listener index is a snapshot of strong references (see the
/// [`DefaultEventPublisher::listeners`] field documentation): it is collected and
/// frozen in the `after_all_ready` batch and cleared in the `before_destroy` batch.
///
/// ---
///
/// 默认事件发布器。
///
/// 条件注册：仅当用户未提供任何 [`EventPublisher`] 实现时注册本默认实现，
/// 否则自动退位让位给用户实现（`on_missing_trait` 语义）。
///
/// 组件名显式指定为 `defaultEventPublisher`（而非结构体默认名），
/// 遵循插件默认实现命名约束，避免与用户同名结构体在注册期撞名。
///
/// 监听器索引为强引用快照（见 [`DefaultEventPublisher::listeners`] 字段
/// 文档）：`after_all_ready` 批次收集并冻结，`before_destroy` 批次清空。
#[component(
    name = "defaultEventPublisher",
    condition = crate::ComponentCondition::on_missing_trait::<dyn EventPublisher>()
)]
pub(crate) struct DefaultEventPublisher {
    /// Event type → listener list (collection order preserved).
    ///
    /// Lifecycle: collected once in the `after_all_ready` batch (filled via `get_mut`)
    /// → frozen (zero-lock reads during runtime dispatch) → cleared once in the
    /// `before_destroy` batch (releases all strong references to listeners and breaks
    /// the "listener ↔ publisher" reference cycle).
    /// The list is carried as `Arc<Vec<_>>`: `publish` clones the outer Arc (a single
    /// refcount bump, zero heap allocation) to obtain an owned snapshot, then dispatches across
    /// await points — the snapshot stays alive independently of `FreezeCell`, so no borrow into
    /// the cell crosses an await, and the concurrency window between clearing at destruction time
    /// and a new read only exists for an instant inside `get`.
    ///
    /// ---
    ///
    /// 事件类型 → 监听器列表（保持收集顺序）。
    ///
    /// 生命周期：`after_all_ready` 批次收集一次（`get_mut` 填充）→ 冻结
    /// （运行期分派零锁读）→ `before_destroy` 批次清空一次（释放全部
    /// 监听器强引用，断开“监听器 ↔ 发布器”引用环）。
    /// 列表以 `Arc<Vec<_>>` 承载：`publish` 克隆外层 Arc（单次计数、零堆
    /// 分配）取得独立快照后跨 await 分派——快照由本地 Arc 保活，不会让指向
    /// `FreezeCell` 内部的借用跨 await，销毁期清空与新读的并发窗口仅存在于
    /// get 内部瞬间。
    listeners: FreezeCell<ListenerIndex>,
}

/// Listener index: event type → listener list (`Arc<Vec<_>>` enables allocation-free
/// clones during dispatch)
///
/// ---
///
/// 监听器索引：事件类型 → 监听器列表（`Arc<Vec<_>>` 供分派期零分配克隆）
type ListenerIndex = HashMap<TypeId, Arc<Vec<Box<dyn AnyEventListener>>>>;

impl DefaultEventPublisher {
    /// Collects every listener registered by `#[event_listener]` and builds the event type index.
    ///
    /// Called by this component's `after_all_ready` batch (a frozen-view query after
    /// all container components have been created): the repository and creation order are
    /// frozen, and components are matched to registrations by their declared type (so
    /// `#[aspect]`-proxied components are collected as their original type).
    ///
    /// ---
    ///
    /// 收集所有 `#[event_listener]` 注册的监听器，构建事件类型索引。
    ///
    /// 由本组件 `after_all_ready` 批次调用（容器全部组件 create 完成后的
    /// 冻结视图查询）：repository 与创建顺序已冻结，按组件的声明类型匹配注册项
    /// （被 `#[aspect]` 代理的组件按原类型收集）。
    fn collect_listeners(&self, container: &ComponentContainer) -> anyhow::Result<()> {
        let Some(map) = self.listeners.get_mut() else {
            return Ok(()); // 索引已冻结（重复调用防御）
        };

        let Some(repo) = container.repository.get() else {
            return Ok(());
        };

        // 按声明类型索引已创建组件（兼容被 #[aspect] 代理的组件：其运行期 type_id 为代理类型 P，
        // 声明类型 declared_type_id 仍为原类型 T），按创建顺序收集以保证监听分派顺序确定
        type DeclaredInstances<'a> = Vec<(&'a str, Arc<dyn Any + Send + Sync>)>;
        let mut by_declared_type: HashMap<TypeId, DeclaredInstances<'_>> = HashMap::new();
        if let Some(order) = container.order.get() {
            for name in order {
                if let Some(processor) = repo.get(name)
                    && let Some(arc_any) = processor.get_declared_inner_arc_any()
                {
                    by_declared_type
                        .entry(processor.declared_type_id())
                        .or_default()
                        .push((name.as_str(), arc_any));
                }
            }
        }

        for reg in inventory::iter::<EventListenerRegistration> {
            let Some(instances) = by_declared_type.get(&reg.impl_type_id) else {
                continue;
            };
            for (name, arc_any) in instances {
                // adapter 还原出 `Box<dyn AnyEventListener>`，其内部持有组件实例的
                // 强引用：索引直接持有，分派免 upgrade；销毁前由 before_destroy
                // 清空断环
                let listener = (reg.adapter)(arc_any.clone());
                // 登记日志：发布器收集到的监听器实例名与监听事件类型
                tracing::debug!(
                    "Collected event listener '{}' for {:?}",
                    name,
                    listener.event_type_id()
                );
                let bucket = map.entry(reg.event_type_id).or_default();
                Arc::get_mut(bucket)
                    .expect("listener bucket must be uniquely owned during collection")
                    .push(listener);
            }
        }
        Ok(())
    }
}

/// Container-level lifecycle: when the listener index is collected and cleared
///
/// - [`ComponentLifecycle::after_all_ready`]: collects the listeners once all
///   components are ready and freezes the index (runtime dispatch is lock-free from
///   then on)
/// - [`ComponentLifecycle::before_destroy`]: clears the listener strong references
///   before destruction, breaking the "listener ↔ publisher" reference cycle (the
///   Arc count of each component drops to 1 when it is destroyed)
///
/// ---
///
/// 容器级生命周期：监听器索引的收集与清空时机
///
/// - [`ComponentLifecycle::after_all_ready`]：全部组件就绪后收集监听器并
///   冻结索引（此后运行期分派零锁读）
/// - [`ComponentLifecycle::before_destroy`]：销毁前清空监听器强引用，
///   断开"监听器 ↔ 发布器"引用环（组件销毁时 Arc 计数归 1）
#[lifecycle]
#[async_trait]
impl ComponentLifecycle for DefaultEventPublisher {
    async fn after_all_ready(&self, container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
        self.collect_listeners(container)?;
        // 收集完成：冻结索引为不可变快照，此后运行期分派零锁读
        self.listeners.freeze();
        Ok(())
    }

    async fn before_destroy(&self, _container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
        // 清空监听器强引用：断开"监听器 ↔ 发布器"引用环（销毁循环前批次执行，
        // 此时全部组件存活、无并发读者）
        self.listeners.clear();
        Ok(())
    }
}

#[injectable]
#[async_trait]
impl EventPublisher for DefaultEventPublisher {
    async fn publish(&self, event: &dyn AppEvent) -> anyhow::Result<()> {
        // 完全限定语法取分桶键（AppEvent 内嵌 Any 槽位）
        let event_type_id = Any::type_id(event);

        // 收集阶段已写入（after_all_ready 批次）；未收集时按无监听器处理。
        // 克隆外层 Arc（单次计数、零堆分配）取得独立快照后跨 await 分派：
        // 快照由本地 Arc 保活，不借用 FreezeCell 内部存储
        if let Some(listeners) = self
            .listeners
            .get()
            .and_then(|map| map.get(&event_type_id))
            .cloned()
        {
            for listener in listeners.iter() {
                // 强引用监听器：before_destroy 清空前始终存活，直接分派
                if let Err(e) = listener.on_event_any(event).await {
                    tracing::error!(
                        "Event listener failed for '{}': {:#}",
                        std::any::type_name_of_val(event),
                        e
                    );
                }
            }
        }
        Ok(())
    }
}
