//! # Component conditional registration model
//!
//! Provides "conditional registration" support for components: conditions are evaluated uniformly
//! during the **registration phase** (aligned with the semantics of Spring `@Conditional` at the
//! bean definition phase), and the evaluation result is independent of the component creation order.
//!
//! Flow: all component definitions (inventory factories shaped by definition transformers) are
//! installed → the condition filtering step of the component loader evaluates the conditions
//! against a full-registration snapshot in a single round → components that do not qualify are
//! removed from the repository uniformly.
//!
//! ---
//!
//! # 组件条件注册模型
//!
//! 提供组件"条件注册"支持：条件在**注册期**统一评估（对齐 Spring bean
//! definition 期 `@Conditional` 语义），评估结果与组件创建顺序无关。
//!
//! 流程：全部组件定义（inventory 工厂经定义转换器塑形）安装后 → 组件加载器的
//! 条件过滤步骤基于注册全量快照单轮评估 → 不满足者从仓库统一移除。

use crate::model::component::ComponentContainer;
use crate::utils::core_util::get_config_value_by_path;
use crate::utils::inner_util::{build_component_indexes, build_trait_impl_index};
use std::any::TypeId;
use std::collections::{HashMap, HashSet};
use toml::Value;

/// Component condition declaration
///
/// Generated from the `#[component(condition = ...)]` macro argument; evaluated once during the
/// registration phase through the factory's lazy condition constructor, and then uniformly evaluated
/// before components are created.
///
/// ---
///
/// 组件条件声明
///
/// 由 `#[component(condition = ...)]` 宏参数生成，经工厂的惰性构造函数
/// 在注册期求值一次，随后在组件创建前统一评估。
#[derive(Clone, Copy)]
pub enum ComponentCondition {
    /// No other registered component has this concrete type (the "default implementation + user
    /// override" scenario)
    ///
    /// ---
    ///
    /// 无其他已注册组件是此具体类型（"默认实现 + 用户覆盖"场景）
    OnMissingType(fn() -> TypeId),
    /// No other registered component implements this trait (the trait-replaces-default scenario)
    ///
    /// ---
    ///
    /// 无其他已注册组件实现此 trait（trait 替换默认实现场景）
    OnMissingTrait(fn() -> TypeId),
    /// The global configuration contains the given dot-separated path (optionally with an expected
    /// value)
    ///
    /// ---
    ///
    /// 全局配置中存在指定点分路径的键（可选期望值）
    OnProperty {
        key: &'static str,
        expected: Option<&'static str>,
    },
    /// User-defined condition function
    ///
    /// ---
    ///
    /// 用户自定义条件函数
    Custom(fn(&ConditionContext) -> bool),
}

impl ComponentCondition {
    /// Condition: no other registered component has type `T`
    ///
    /// ---
    ///
    /// 条件：无其他已注册组件是类型 `T`
    pub fn on_missing_type<T: 'static>() -> Self {
        Self::OnMissingType(TypeId::of::<T>)
    }

    /// Condition: no other registered component implements trait `T` (pass the `dyn Trait`)
    ///
    /// ---
    ///
    /// 条件：无其他已注册组件实现 trait `T`（传入 `dyn Trait`）
    pub fn on_missing_trait<T: ?Sized + 'static>() -> Self {
        Self::OnMissingTrait(TypeId::of::<T>)
    }

    /// Condition: the given dot-separated path exists in the global configuration
    ///
    /// ---
    ///
    /// 条件：全局配置中存在该点分路径键
    pub fn on_property(key: &'static str) -> Self {
        Self::OnProperty {
            key,
            expected: None,
        }
    }

    /// Condition: the string value of that key in the global configuration equals the expected value
    ///
    /// ---
    ///
    /// 条件：全局配置中该键的字符串值等于期望值
    pub fn on_property_eq(key: &'static str, expected: &'static str) -> Self {
        Self::OnProperty {
            key,
            expected: Some(expected),
        }
    }

    /// Evaluates the condition
    ///
    /// `candidate` is the name of the component currently being evaluated and is used to exclude
    /// "the component itself" — for example, the condition of a default implementation is "no other
    /// implementation", so it must not count itself as part of the registered set.
    /// `config` is the merged global configuration (already written into the container when
    /// conditions are evaluated during registration).
    ///
    /// ---
    ///
    /// 评估条件
    ///
    /// `candidate` 为当前被评估的组件名，用于排除"组件自己"——
    /// 例如默认实现的条件是"无其他实现"，不应把自己计入已注册集合。
    /// `config` 为合并后的全局配置（注册期条件评估时已写入容器）。
    pub(crate) fn evaluate(&self, ctx: &ConditionContext, candidate: &str, config: &Value) -> bool {
        match self {
            Self::OnMissingType(get_type_id) => {
                let target = get_type_id();
                !ctx.has_other_instance_of_type(&target, candidate)
            }
            Self::OnMissingTrait(get_trait_id) => {
                let target = get_trait_id();
                let Some(impl_types) = ctx.registered_trait_impls.get(&target) else {
                    return true;
                };
                !impl_types
                    .iter()
                    .any(|impl_type| ctx.has_other_instance_of_type(impl_type, candidate))
            }
            Self::OnProperty { key, expected } => {
                let Some(value) = get_config_value_by_path(config, key) else {
                    return false;
                };
                match expected {
                    Some(exp) => value.as_str().is_some_and(|s| s == *exp),
                    None => true,
                }
            }
            Self::Custom(evaluate_fn) => evaluate_fn(ctx),
        }
    }
}

/// Condition evaluation context (full-registration snapshot)
///
/// Built once before evaluation starts and kept unchanged during evaluation: this guarantees that
/// the result of the single-round evaluation is independent of the evaluation order (chained
/// mutually exclusive conditions are not iterated to a fixed point; predictable semantics take
/// priority).
///
/// ---
///
/// 条件评估上下文（注册全量快照）
///
/// 在评估开始前一次性构建，评估过程中保持不变：保证单轮评估的结果
/// 与评估顺序无关（链式互斥条件不做不动点迭代，语义可预测优先）。
pub struct ConditionContext {
    /// Snapshot of all registered component names
    ///
    /// ---
    ///
    /// 全量已注册组件名快照
    registered_names: HashSet<String>,
    /// Registered type -> list of instance names
    ///
    /// Contains both the runtime instance type (the proxy type after an aspect wraps the component)
    /// and the declared type (the original component type), so declared-type conditions
    /// (`on_missing_type::<T>`) and instance-based trait checks both see the registration.
    ///
    /// ---
    ///
    /// 已注册类型 → 实例名列表
    ///
    /// 同时登记运行期实例类型（切面包装后为代理类型）与声明类型（原组件类型），
    /// 使按声明类型的条件（`on_missing_type::<T>`）与按实例的 trait 判断都能看到该注册。
    type_instance_index: HashMap<TypeId, Vec<String>>,
    /// trait -> list of registered implementing types (all inventory registrations, intersected
    /// with registered components)
    ///
    /// ---
    ///
    /// trait → 已注册实现类型列表（inventory 全量注册，与已注册组件求交使用）
    registered_trait_impls: HashMap<TypeId, Vec<TypeId>>,
}

impl ConditionContext {
    /// Builds the full-registration snapshot (container repository + inventory trait registrations)
    ///
    /// Only called during the registration phase of component loading (before component creation,
    /// during the single-threaded startup phase), so there is no lock contention risk.
    ///
    /// ---
    ///
    /// 构建注册全量快照（容器仓库 + inventory trait 注册）
    ///
    /// 仅在组件加载的注册期调用（组件创建前，单线程启动阶段），无锁竞争风险。
    pub(crate) fn snapshot(container: &ComponentContainer) -> Self {
        let repository = container
            .repository
            .get()
            .expect("repository must be initialized during registration");

        // 实例类型 → 实例名（建图与 trait 判断使用）
        let (registered_names, mut type_instance_index) = build_component_indexes(repository);

        // 声明类型 → 实例名：切面代理后实例类型是代理 P，条件判断仍需看到原类型 T
        for (name, processor) in repository.iter() {
            let declared_type_id = processor.declared_type_id();
            let names = type_instance_index.entry(declared_type_id).or_default();
            if !names.iter().any(|existing| existing == name) {
                names.push(name.clone());
            }
        }

        // trait → 已注册实现类型列表（与建图 trait 展开共用同一索引构建工具）
        let registered_trait_impls = build_trait_impl_index();

        Self {
            registered_names,
            type_instance_index,
            registered_trait_impls,
        }
    }

    /// Returns whether a component with the given name is registered (for custom condition queries)
    ///
    /// ---
    ///
    /// 指定名字的组件是否已注册（自定义条件查询用）
    pub fn has_component(&self, name: &str) -> bool {
        self.registered_names.contains(name)
    }

    /// Returns whether the given type is registered (declared or runtime instance type)
    ///
    /// ---
    ///
    /// 指定类型是否已注册（声明类型或运行期实例类型）
    pub fn has_type(&self, type_id: &TypeId) -> bool {
        self.type_instance_index.contains_key(type_id)
    }

    /// Returns whether the concrete type has any registered instance other than `candidate`
    ///
    /// ---
    ///
    /// 该具体类型是否存在除 `candidate` 之外的其他已注册实例
    fn has_other_instance_of_type(&self, type_id: &TypeId, candidate: &str) -> bool {
        self.type_instance_index
            .get(type_id)
            .is_some_and(|names| names.iter().any(|n| n != candidate))
    }
}
