//! # Component assembly flow (loading and destruction)
//!
//! Implementation of the `ComponentContainer` lifecycle methods: definition collection and
//! transformation -> registration and condition filtering -> graph building -> topological sort ->
//! creation with immediate initialization -> container-ready batch (after_all_ready), plus the
//! before-destruction batch (before_destroy) and reverse-order destruction.
//!
//! Kept separate from the container query API (see [`super`]): assembly is a one-off startup-time
//! process, while queries are the high-frequency runtime API. Startup-local data such as the load
//! plan is released as soon as loading completes.
//!
//! ---
//!
//! # 组件装配流程（加载与销毁）
//!
//! `ComponentContainer` 生命周期方法的实现：定义收集与变换 → 注册与条件过滤 → 建图
//! → 拓扑排序 → 创建并立即初始化 → 容器就绪批次（after_all_ready），
//! 以及销毁前批次（before_destroy）与逆序销毁。
//!
//! 与容器查询 API（见 [`super`]）分离：装配是启动期一次性过程，
//! 查询是运行期高频 API。加载计划等启动期局部数据在加载完成后即释放。

use super::lifecycle::{LifecycleRegistration, build_lifecycle_index};
use super::{
    ComponentContainer, ComponentDefinition, ComponentKey, ComponentLifecycle, ComponentProcessor,
    ComponentProcessorFactory, DefinitionSet, DefinitionTransformerRegistry, PrimaryRegistration,
    TraitImplRegistration,
};
use crate::model::condition::{ComponentCondition, ConditionContext};
use crate::model::context::global_context::{clear_container_snapshot, install_container_snapshot};
use crate::utils::inner_util::{
    build_component_indexes, build_impl_registration_index, build_trait_impl_index, find_cycle_path,
};
use anyhow::{Context, anyhow};
use std::any::TypeId;
use std::collections::{HashMap, HashSet, VecDeque};
use std::sync::Arc;
use toml::Value;

// =============================================================================
// ComponentContainer 生命周期方法（加载与销毁）
// =============================================================================

impl ComponentContainer {
    /// Loads and initializes all components
    ///
    /// Consists of three steps:
    /// 1. Definition and registration phase: collect the inventory factories into transformable
    ///    definitions, apply the registered definition transformers, verify name uniqueness, install
    ///    processors, filter by conditions, and build the indexes needed by the creation phase.
    /// 2. Creation and initialization phase: build the graph by expanding the three kinds of
    ///    dependencies (name/trait/type) → Kahn topological sort → create in order, and **initialize
    ///    each component immediately** after its creation completes (init semantics: executed right
    ///    after injection completes, corresponding to Spring `@PostConstruct`; the topological order
    ///    guarantees dependency components finish initialization first).
    /// 3. Container-ready phase: execute `ComponentLifecycle::after_all_ready` as a batch in creation
    ///    order (the finalization of both framework built-in components and user components happens
    ///    in this batch, such as collecting listeners for the default event publisher).
    ///
    /// Uses an arc-self receiver: create callbacks need an `Arc<ComponentContainer>` for constructor
    /// injection, so the container's own Arc clone is passed down directly here.
    /// `config` is the merged global configuration (borrowed as `&Arc`, consistent with the container
    /// receiver form): it is cloned internally on demand (dispatched to component create).
    /// `enable_global_snapshot` controls whether the global container snapshot is installed (the data
    /// source of `app_container`).
    /// `transformers` holds the definition transformers registered by plugins during `assemble`; it is
    /// applied after collection and before installation.
    ///
    /// ---
    ///
    /// 加载并初始化所有组件
    ///
    /// 包含三个步骤：
    /// 1. 定义与注册阶段：收集 inventory 工厂为可变换定义、应用已注册的定义转换器、
    ///    校验名称唯一并安装处理器、条件过滤，构建创建阶段索引。
    /// 2. 创建与初始化阶段：建图展开三类依赖（名称/trait/类型）→ Kahn 拓扑
    ///    排序 → 按序创建，每个组件创建完成后**立即初始化**（init 语义：注入完成后
    ///    即执行，对应 Spring `@PostConstruct`；拓扑序保证依赖组件先完成初始化）。
    /// 3. 容器就绪阶段：按创建顺序批次执行 `ComponentLifecycle::after_all_ready`
    ///    （框架内置组件与用户组件的收尾均在此批次完成，如默认事件发布器的
    ///    监听器收集）。
    ///
    /// 采用 arc-self 接收者：create 回调需要 `Arc<ComponentContainer>` 做构造器注入，
    /// 此处直接向下传递自身的 Arc 克隆。
    /// `config` 为合并后的全局配置（`&Arc` 借用，与容器接收者形态统一）：
    /// 内部按需 clone（组件 create 分发）。
    /// `enable_global_snapshot` 控制是否安装全局容器快照（`app_container` 的数据来源）。
    /// `transformers` 为插件在 `assemble` 阶段注册的定义转换器，在定义收集后、安装前应用。
    pub(crate) async fn load(
        self: &Arc<Self>,
        config: &Arc<Value>,
        enable_global_snapshot: bool,
        transformers: DefinitionTransformerRegistry,
    ) -> anyhow::Result<()> {
        let plan = register_components(self, config, transformers)?;
        run_creation(plan, self, config).await?;
        // 全部组件创建与初始化完成：冻结全部存储为不可变快照，
        // 此后运行期查询零锁读，装配期写被类型层面拒绝
        self.freeze_all();
        run_after_all_ready(self).await?;
        if enable_global_snapshot {
            // 批次后安装组件容器快照：批次回调经钩子参数 `&Arc<ComponentContainer>`
            // 访问容器（不依赖全局快照），此后运行期任意线程可经 `app_container`读取
            install_container_snapshot(self);
            tracing::info!("Global container snapshot installed: [app_container]");
        }
        Ok(())
    }

    /// Freezes all storage into immutable snapshots (the boundary between the assembly phase and the
    /// runtime)
    ///
    /// ---
    ///
    /// 冻结全部存储为不可变快照（装配期 → 运行期的分界点）
    fn freeze_all(&self) {
        self.repository.freeze();
        self.trait_obj_cache.freeze();
        self.type_instance_names.freeze();
        self.trait_instance_names.freeze();
        self.primary_by_type.freeze();
        self.order.freeze();
    }

    /// Shuts down and destroys all components
    ///
    /// The destruction order is the reverse of the creation order (components created later are
    /// destroyed first, keeping the dependency direction safe).
    /// Before the destruction loop, the container-level `before_destroy` batch is executed first (the
    /// global caches are not yet cleared and all beans are alive, so they can resolve each other).
    /// Uses an arc-self receiver: the before_destroy callbacks need `&Arc<ComponentContainer>` (the
    /// container models shared access as an Arc, so the callback signature matches what
    /// `AppContext::container()` returns).
    ///
    /// ---
    ///
    /// 关闭并销毁所有组件
    ///
    /// 销毁顺序为创建顺序的逆序（后创建者先销毁，保证依赖方向安全）。
    /// 销毁循环前先批次执行容器级 `before_destroy`（此时全局缓存未清空、
    /// 全部 bean 存活可互相解析）。
    /// 采用 arc-self 接收者：before_destroy 回调需要 `&Arc<ComponentContainer>`
    /// （容器以 Arc 建模共享访问，回调签名与 `AppContext::container()` 形态一致）。
    pub(crate) async fn shutdown(self: &Arc<Self>) -> anyhow::Result<()> {
        // 1. 取回创建顺序列表（take 幂等：防止多次 shutdown 重复执行）
        let sorted_keys: Vec<ComponentKey> = self.order.take().unwrap_or_default();

        if sorted_keys.is_empty() {
            tracing::warn!("No components to shutdown or creation order is already empty.");
            return Ok(());
        }

        // 2. 清空全局组件容器快照（before_destroy 批次前；未安装时为空操作）：
        //    批次回调经钩子参数访问容器（不依赖全局快照），此后运行期迟到读者
        //    经 `app_container` 安全失败
        clear_container_snapshot();

        // 3. 容器级 before_destroy 批次（销毁循环前执行：全部 bean 存活、
        //    缓存完整，回调内可解析任意依赖；失败记日志不中断）
        run_before_destroy(self, &sorted_keys).await;

        // 4. 销毁前先清空 trait object 缓存与实例名索引，释放对组件实例的额外引用，
        //    确保后续 destroy() 中 Arc::try_unwrap 的 refcount 为 1。
        self.trait_obj_cache.clear();
        self.type_instance_names.clear();
        self.trait_instance_names.clear();
        self.primary_by_type.clear();

        // 5. 取回仓库所有权，逆序移除并调用 destroy
        let mut repo = self.repository.take().unwrap_or_default();
        for key in sorted_keys.iter().rev() {
            if let Some(mut processor) = repo.remove(key) {
                // 销毁失败只记录错误，不中断流程，保证其他组件有机会销毁
                if let Err(e) = processor.destroy().await {
                    tracing::error!("Error destroying component '{}': {:?}", key, e);
                } else {
                    tracing::debug!("Component '{}' destroyed successfully.", key);
                }
            }
        }

        Ok(())
    }
}

// =============================================================================
// 注册阶段
// =============================================================================

/// Component load plan (the product of the registration phase, used only locally during startup and
/// released once loading completes)
///
/// ---
///
/// 组件加载计划（注册阶段产物，仅启动期局部使用，加载完成即释放）
struct LoadPlan {
    /// Component name -> creation plan entry
    ///
    /// ---
    ///
    /// 组件名 → 创建计划条目
    entries: HashMap<String, PlanEntry>,
    /// Trait implementation index: trait_type_id -> all implementing concrete types (used to expand
    /// trait dependencies)
    ///
    /// ---
    ///
    /// trait 实现索引：trait_type_id → 所有实现的具体类型（trait 依赖展开用）
    trait_impl_index: HashMap<TypeId, Vec<TypeId>>,
    /// Concrete type -> instance name list index (used to expand trait dependencies, avoiding
    /// repository scans during graph building)
    ///
    /// ---
    ///
    /// 具体类型 → 实例名列表 索引（trait 依赖展开使用，避免建图期间扫描仓库）
    type_instance_index: HashMap<TypeId, Vec<String>>,
    /// Implementing type -> matching trait implementation registration list (one-to-many, used by
    /// populate to fill the cache)
    ///
    /// ---
    ///
    /// 实现类型 → 匹配的 trait 实现注册列表（一对多，populate 填充缓存用）
    impl_registration_index: HashMap<TypeId, Vec<&'static TraitImplRegistration>>,
}

/// Creation plan of a single component (dependency declarations come from compile-time factory
/// metadata)
///
/// ---
///
/// 单个组件的创建计划（依赖声明来自编译期工厂元数据）
struct PlanEntry {
    /// Name dependencies (component name list)
    ///
    /// ---
    ///
    /// 名称依赖（组件名列表）
    dependencies: Vec<String>,
    /// List of TypeIds of trait dependencies (expanded into all implementing components when building
    /// the graph)
    ///
    /// ---
    ///
    /// trait 依赖的 TypeId 列表（建图时展开为全部实现组件）
    trait_dependencies: Vec<TypeId>,
    /// List of TypeIds of concrete type dependencies (expanded into all instances of that type when
    /// building the graph; used for unnamed `Arc<T>` injection, since a component may define a custom
    /// name)
    ///
    /// ---
    ///
    /// 具体类型依赖的 TypeId 列表（建图时展开为该类型全部实例；
    /// 无名称注入 `Arc<T>` 时使用，组件可能自定义名称）
    type_dependencies: Vec<TypeId>,
    /// Condition declaration: None means unconditional registration; Some is a condition already
    /// evaluated during registration
    ///
    /// ---
    ///
    /// 条件声明：None 无条件注册；Some 为注册期已求值的条件
    condition: Option<ComponentCondition>,
}

/// Component registration phase
///
/// Collects the inventory factories into transformable definitions, applies the definition
/// transformers registered during the plugin assembly phase, verifies name uniqueness, installs the
/// processors into the container repository, filters by conditions, builds the indexes required by
/// the creation phase, and returns the load plan.
///
/// ---
///
/// 注册组件阶段
///
/// 将 inventory 工厂收集为可变换定义，应用插件装配期注册的定义转换器，
/// 校验名称唯一性并安装处理器到容器仓库，条件过滤后构建创建阶段所需的索引，
/// 返回加载计划。
fn register_components(
    container: &Arc<ComponentContainer>,
    config: &Value,
    transformers: DefinitionTransformerRegistry,
) -> anyhow::Result<LoadPlan> {
    // 1. 收集 inventory 定义为可变换定义集
    let mut definitions = DefinitionSet::from_definitions(collect_definitions());

    // 2. 定义期转换（新增/移除/替换），按 order 升序稳定执行
    transformers.apply_all(&mut definitions, config)?;

    // 3. 名称唯一校验 + 构造处理器并安装到仓库
    let mut entries = install_definitions(container, definitions.into_definitions())?;

    // 4. 注册期条件过滤（不满足的组件从仓库与计划中移除，不参与创建）
    filter_components_by_condition(&mut entries, container, config)?;

    // 5. 构建 primary 索引（条件过滤后，校验 primary 名字对应组件存在、同类型唯一）
    build_primary_index(container)?;

    // 6. 构建创建阶段所需索引（启动期局部数据，加载完成后即释放）
    let trait_impl_index = build_trait_impl_index();
    let impl_registration_index = build_impl_registration_index();
    // 组件名快照已由 entries 的 key 集表达（条件过滤同步移除仓库与计划，两者等价）
    let (_, type_instance_index) = build_component_indexes(
        container
            .repository
            .get()
            .expect("repository must be initialized during registration"),
    );

    Ok(LoadPlan {
        entries,
        trait_impl_index,
        type_instance_index,
        impl_registration_index,
    })
}

/// Collects the inventory factories into transformable definitions
///
/// The lazy condition constructor is evaluated here (registration-time semantics); the static
/// constructor function pointer is wrapped into a boxed closure so that both origins share the same
/// definition representation.
///
/// ---
///
/// 将 inventory 工厂收集为可变换定义
///
/// 惰性条件构造函数在此求值（注册期语义）；静态构造器函数指针包装为装箱闭包，
/// 使静态与动态来源共用同一种定义表示。
fn collect_definitions() -> Vec<ComponentDefinition> {
    let mut definitions = Vec::new();
    for factory in inventory::iter::<ComponentProcessorFactory> {
        definitions.push(ComponentDefinition {
            name: factory.name.to_string(),
            component_type_id: factory.type_id,
            dependencies: factory
                .dependencies
                .iter()
                .map(|name| (*name).to_string())
                .collect(),
            trait_dependencies: factory.trait_dependencies.to_vec(),
            type_dependencies: factory.type_dependencies.to_vec(),
            condition: factory.condition.map(|get_condition| get_condition()),
            constructor: Arc::new(move || (factory.constructor)()),
        });
    }
    definitions
}

/// Verifies name uniqueness, constructs the processors, and installs them into the repository
///
/// ---
///
/// 校验名称唯一性、构造处理器并安装到仓库
fn install_definitions(
    container: &Arc<ComponentContainer>,
    definitions: Vec<ComponentDefinition>,
) -> anyhow::Result<HashMap<String, PlanEntry>> {
    let mut entries = HashMap::with_capacity(definitions.len());
    let mut registered_names = HashSet::with_capacity(definitions.len());

    for definition in definitions {
        // 严格的名称唯一性检查（组件名即全局唯一 key，跨类型重名亦被拒绝）
        if !registered_names.insert(definition.name.clone()) {
            return Err(anyhow::anyhow!(
                "Duplicate component name detected: '{}'. Component names must be globally unique.",
                definition.name
            ));
        }

        // 构造组件 Wrapper (此时 inner 为 None)，并校验定义声明的类型与处理器一致
        let processor = (definition.constructor)();
        let actual_type_id = processor.declared_type_id();
        if actual_type_id != definition.component_type_id {
            return Err(anyhow!(
                "Component '{}' type mismatch: definition declares {:?}, processor reports {:?}",
                definition.name,
                definition.component_type_id,
                actual_type_id
            ));
        }
        container
            .repository
            .get_mut()
            .expect("repository must be mutable during registration")
            .insert(definition.name.clone(), processor);

        entries.insert(
            definition.name,
            PlanEntry {
                dependencies: definition.dependencies,
                trait_dependencies: definition.trait_dependencies,
                type_dependencies: definition.type_dependencies,
                condition: definition.condition,
            },
        );
    }

    Ok(entries)
}

/// Condition filtering during registration
///
/// Two-phase semantics: after all definitions have been installed, conditions are evaluated
/// uniformly, and components that do not qualify are removed from the repository and the creation
/// plan so that they take no part in later creation. Conditions depend only on "registration
/// information + global configuration", so the evaluation result is independent of the component
/// creation order (aligned with the semantics of Spring's bean definition phase condition evaluation).
///
/// Single-round evaluation + full-registration snapshot: the snapshot taken when evaluation starts
/// stays unchanged throughout the evaluation, so chained mutually exclusive conditions (A requires B
/// to be absent, B requires A to be absent) both register; there is no fixed-point iteration, and
/// predictable semantics take priority.
///
/// Condition declarations may come from inventory factories or transformer-supplied definitions;
/// filtering applies uniformly to every installed definition.
///
/// ---
///
/// 注册期条件过滤
///
/// 两阶段语义：全部定义安装完成后统一评估，不满足者从仓库与创建
/// 计划中移除，使其不参与后续创建。条件仅依赖"注册信息 + 全局配置"，
/// 评估结果与组件创建顺序无关（对齐 Spring 的 bean definition 期条件评估语义）。
///
/// 单轮评估 + 全量注册快照：评估开始时的快照在整个评估过程中保持不变，
/// 链式互斥条件（A 条件是 B 不存在、B 条件是 A 不存在）两者都注册，
/// 不做不动点迭代，语义可预测优先。
///
/// 条件声明可来自 inventory 工厂或转换器生成的定义；条件过滤对全部已安装定义统一执行。
fn filter_components_by_condition(
    entries: &mut HashMap<String, PlanEntry>,
    container: &Arc<ComponentContainer>,
    config: &Value,
) -> anyhow::Result<()> {
    // 快速路径：无任何条件声明
    if !entries.values().any(|e| e.condition.is_some()) {
        return Ok(());
    }

    // 1. 构建注册全量快照（单轮评估的固定上下文）
    let ctx = ConditionContext::snapshot(container);

    // 2. 单轮评估，收集不满足者
    let mut to_remove: Vec<String> = Vec::new();
    for (name, entry) in entries.iter() {
        if let Some(condition) = &entry.condition
            && !condition.evaluate(&ctx, name, config)
        {
            to_remove.push(name.clone());
        }
    }

    // 3. 统一移除：仓库 + 创建计划（创建阶段索引在过滤后构建，天然不含被移除组件）
    for name in &to_remove {
        container
            .repository
            .get_mut()
            .expect("repository must be mutable during condition filtering")
            .remove(name);
        entries.remove(name);
        tracing::debug!("Component '{}' skipped: condition not satisfied", name);
    }

    Ok(())
}

/// Builds the primary instance index
///
/// Executed after condition filtering: iterates over the inventory `PrimaryRegistration` entries and
/// verifies declaration existence and uniqueness (aligned with full validation at startup):
/// - the primary name must refer to a registered component; if removed by a condition → fail-fast
/// - only one primary is allowed per concrete type
///
/// ---
///
/// 构建 primary（首要实例）索引
///
/// 在条件过滤后执行：遍历 inventory `PrimaryRegistration`，
/// 校验声明存在性与唯一性（对齐启动期全量验证语义）：
/// - primary 名字必须对应已注册组件；被条件移除 → fail-fast
/// - 同一具体类型只允许一个 primary
fn build_primary_index(container: &ComponentContainer) -> anyhow::Result<()> {
    for reg in inventory::iter::<PrimaryRegistration> {
        let type_id = reg.type_id;

        // 校验：primary 指向的组件必须已注册（条件过滤后仍存在）
        if !container
            .repository
            .get()
            .is_some_and(|r| r.contains_key(reg.name))
        {
            return Err(anyhow!(
                "Primary instance '{}' is not registered (its provider was likely removed by a condition).",
                reg.name
            ));
        }

        // 校验：同类型 primary 唯一
        if let Some(existing) = container
            .primary_by_type
            .get_mut()
            .expect("primary_by_type must be mutable during registration")
            .insert(type_id, reg.name.to_string())
        {
            return Err(anyhow!(
                "Duplicate primary instance for the same type: '{}' and '{}'. Only one primary instance per concrete type is allowed.",
                existing,
                reg.name
            ));
        }
        tracing::debug!(
            "Primary instance registered: '{}' for TypeId={:?}",
            reg.name,
            type_id
        );
    }

    Ok(())
}

// =============================================================================
// 创建阶段（建图 → 拓扑排序 → 按序创建）
// =============================================================================

/// Dependency graph of the creation phase (startup-local data, released once loading completes)
///
/// Edge direction: dependency -> components that depend on it. During the Kahn sort dependencies are
/// dequeued first; once dequeued, the in-degree of all their dependents is decremented, and
/// dependents whose in-degree reaches 0 are enqueued, which naturally guarantees a creation order
/// where "dependencies precede dependents".
///
/// ---
///
/// 创建阶段依赖图（启动期局部数据，加载完成即释放）
///
/// 边方向：依赖项 → 依赖它的组件。Kahn 排序时依赖项先出队，
/// 出队后将其所有依赖者的入度减一，减到 0 的依赖者入队，
/// 天然保证"依赖先于依赖者"的创建顺序。
struct CreationGraph {
    /// Dependency component name -> list of components that depend on it (decrements propagated
    /// after Kahn dequeue)
    ///
    /// ---
    ///
    /// 依赖项组件名 → 依赖它的组件列表（Kahn 出队后传播减度）
    dependents: HashMap<String, Vec<String>>,
    /// Component name -> number of unmet dependencies (Kahn in-degree; the component can be created
    /// once it reaches 0)
    ///
    /// ---
    ///
    /// 组件名 → 未满足的依赖数量（Kahn 入度，减到 0 即可创建）
    in_degree: HashMap<String, usize>,
}

/// Phase one: build the graph + topological sort + create components in order (initialized
/// immediately after creation)
///
/// Cycles are detected once before any component is created (a cycle exists when the sort result is
/// smaller than the total number of components), so a creation failure leaves no partially created
/// component state behind.
/// Each component is **initialized immediately** after its creation completes (init semantics:
/// executed right after injection completes, corresponding to Spring `@PostConstruct`; the
/// topological order guarantees dependency components finish initialization first).
///
/// ---
///
/// 阶段一：建图 + 拓扑排序 + 按序创建组件（创建后立即初始化）
///
/// 环在创建任何组件之前一次性检出（排序结果数小于组件总数即有环），
/// 创建失败不会残留部分已创建的组件状态。
/// 每个组件创建完成后**立即 init**（init 语义：注入完成后即执行，对应 Spring
/// `@PostConstruct`；拓扑序保证依赖组件先完成初始化）。
async fn run_creation(
    plan: LoadPlan,
    container: &Arc<ComponentContainer>,
    config: &Value,
) -> anyhow::Result<()> {
    // 1. 建图：展开三类依赖为边（依赖项 → 依赖者）
    let graph = build_creation_graph(&plan)?;

    // 2. Kahn 拓扑排序：得到"依赖先于依赖者"的创建顺序
    let order = topo_sort_creation(&graph)?;

    // 3. 按序迭代创建，创建完成后立即初始化
    for name in &order {
        create_one(container, name, &plan, config).await?;
        init_one(container, name).await?;
    }

    Ok(())
}

/// Builds the graph: expands each component's three kinds of dependency declarations into concrete
/// component names and builds the dependency edges
///
/// Dependency declarations come from the registration-phase snapshot; there are no dynamic
/// dependencies at creation time:
/// - name dependency: the edge is built directly (fail-fast if the dependency is not registered)
/// - trait dependency: expanded into all instances of all implementing components (fail-fast if there
///   is no implementation or no instance)
/// - type dependency: expanded into all instances of that type (fail-fast if there is no instance)
///
/// The three kinds of dependencies are deduplicated and merged when building edges; otherwise both
/// the in-degree and duplicate edges would be distorted.
///
/// ---
///
/// 建图：把每个组件的三类依赖声明展开为具体组件名，构建依赖边
///
/// 依赖声明来自注册期快照，创建期无动态依赖：
/// - 名称依赖：直接建边（依赖未注册 fail-fast）
/// - trait 依赖：展开为全部实现组件的全部实例（无实现/无实例 fail-fast）
/// - 类型依赖：展开为该类型的全部实例（无实例 fail-fast）
///
/// 三类依赖在建边时统一去重合并，否则入度与重复边都会失真。
fn build_creation_graph(plan: &LoadPlan) -> anyhow::Result<CreationGraph> {
    let mut dependents: HashMap<String, Vec<String>> = HashMap::new();
    let mut in_degree: HashMap<String, usize> = HashMap::new();

    for name in plan.entries.keys() {
        let entry = &plan.entries[name];
        // 去重后的直接依赖集合（四类依赖可能指向同一组件，合并为唯一边）
        let mut deps: HashSet<String> = HashSet::new();

        // 1. 名称依赖：依赖未注册时在此 fail-fast
        for dep_name in &entry.dependencies {
            if !plan.entries.contains_key(dep_name.as_str()) {
                return Err(anyhow!(
                    "Component '{}' depends on '{}', but '{}' is not registered.",
                    name,
                    dep_name,
                    dep_name
                ));
            }
            deps.insert(dep_name.clone());
        }

        // 2. trait 依赖：展开为全部实现组件的全部实例
        for trait_type_id in &entry.trait_dependencies {
            let impls = plan
                .trait_impl_index
                .get(trait_type_id)
                .ok_or_else(|| {
                    anyhow!(
                        "Component '{}' depends on a trait (TypeId={:?}) that has no registered implementations",
                        name,
                        trait_type_id
                    )
                })?;

            let mut resolved_any = false;
            for impl_type_id in impls.iter() {
                let instance_names = plan
                    .type_instance_index
                    .get(impl_type_id)
                    .ok_or_else(|| {
                        anyhow!(
                            "Component '{}' depends on a trait (TypeId={:?}), but its implementation type {:?} is not registered",
                            name,
                            trait_type_id,
                            impl_type_id
                        )
                    })?;
                for impl_name in instance_names {
                    deps.insert(impl_name.clone());
                    resolved_any = true;
                }
            }

            if !resolved_any {
                return Err(anyhow!(
                    "Component '{}' depends on a trait (TypeId={:?}) that has no registered component instances",
                    name,
                    trait_type_id
                ));
            }
        }

        // 3. 类型依赖：展开为该类型的所有实例
        for type_id in &entry.type_dependencies {
            let instance_names = plan
                .type_instance_index
                .get(type_id)
                .ok_or_else(|| {
                    anyhow!(
                        "Component '{}' depends on type (TypeId={:?}) that has no registered component instances",
                        name,
                        type_id
                    )
                })?;
            for impl_name in instance_names {
                deps.insert(impl_name.clone());
            }
        }

        // 入度 = 去重后的直接依赖数；反向登记依赖者
        in_degree.insert(name.clone(), deps.len());
        for dep in deps {
            dependents.entry(dep).or_default().push(name.clone());
        }
    }

    Ok(CreationGraph {
        dependents,
        in_degree,
    })
}

/// Kahn topological sort: components with in-degree 0 are created first, and decrements are
/// propagated after dequeue
///
/// Returns the creation order (dependencies before dependents). When a cycle exists the sort result
/// is smaller than the total number of components; `find_cycle_path` is called to produce a readable
/// cycle path and then fail-fast.
///
/// ---
///
/// Kahn 拓扑排序：入度为 0 者先创建，出队后传播减度
///
/// 返回创建顺序（依赖先于依赖者）。存在环时排序结果数小于组件总数，
/// 调用 `find_cycle_path` 生成可读的环路径后 fail-fast。
fn topo_sort_creation(graph: &CreationGraph) -> anyhow::Result<Vec<String>> {
    let total = graph.in_degree.len();
    let mut in_degree = graph.in_degree.clone();
    let mut order: Vec<String> = Vec::with_capacity(total);

    // 双端队列（头出尾进）：初始入队所有无依赖组件
    let mut queue: VecDeque<String> = VecDeque::new();
    for (name, degree) in in_degree.iter() {
        if *degree == 0 {
            queue.push_back(name.clone());
        }
    }

    while let Some(name) = queue.pop_front() {
        order.push(name.clone());
        // 该组件即将创建，其依赖者的依赖数减一，减到 0 即可创建
        if let Some(dependents) = graph.dependents.get(&name) {
            for dependent in dependents {
                let degree = in_degree
                    .get_mut(dependent)
                    .ok_or_else(|| anyhow!("Component '{}' has no in-degree entry", dependent))?;
                *degree -= 1;
                if *degree == 0 {
                    queue.push_back(dependent.clone());
                }
            }
        }
    }

    // 有环：剩余入度 > 0 的节点即环成员或依赖环的节点，生成可读路径后报错
    if order.len() < total {
        return Err(anyhow!(
            "Circular dependency detected in components: [{}]",
            find_cycle_path(&graph.dependents, &in_degree)
        ));
    }

    Ok(order)
}

/// Creates a single component
///
/// create is executed using the temporarily-remove pattern: the processor's ownership is taken out
/// first (releasing the borrow of the repository's freeze cell), so that during the await the create
/// callback can read the container for constructor injection (the poll-segment guard lets the
/// assembly task itself through; the write-side borrow is held by the temporarily-remove pattern and
/// does not cross the await, so reads and writes never overlap), and the processor is inserted back
/// afterwards.
/// Once creation completes, the component's trait object cache is populated immediately (so
/// dependents can fetch it by trait during their create phase) and the creation order is recorded
/// (used in reverse order on destruction).
///
/// ---
///
/// 创建单个组件
///
/// 采用 temporarily remove 模式执行 create：先取出处理器所有权（释放对仓库
/// 冻结单元的借用），await 期间 create 回调可读容器做构造器注入（poll 段守卫
/// 放行装配任务自身；写侧借用经 temporarily remove 不跨 await，读写不重叠），
/// 完成后插回。
/// 创建完成后立即填充 trait object 缓存（依赖者 create 阶段即可
/// 按 trait 获取），并记录创建顺序（销毁时逆序使用）。
async fn create_one(
    container: &Arc<ComponentContainer>,
    name: &str,
    plan: &LoadPlan,
    config: &Value,
) -> anyhow::Result<()> {
    let mut processor = container
        .repository
        .get_mut()
        .expect("repository must be mutable during creation")
        .remove(name)
        .ok_or_else(|| anyhow!("Component '{}' not found in repository", name))?;

    // create 回调经 Arc<ComponentContainer> 访问容器做构造器注入，
    // 配置以 Arc 克隆传入（配置组件反序列化使用）
    let create_result = processor
        .create(Arc::clone(container), Arc::new(config.clone()))
        .await
        .with_context(|| format!("Failed to create component: {}", name));
    container
        .repository
        .get_mut()
        .expect("repository must be mutable during creation")
        .insert(name.to_string(), processor);
    create_result?;

    tracing::debug!("Component created: {}", name);

    // 创建后立即缓存该组件的 trait object，
    // 确保后续组件在 create 阶段即可通过 get_component_by_trait 获取依赖
    populate_trait_obj_cache(container, &name.to_string(), &plan.impl_registration_index)?;

    // 记录创建顺序（销毁时逆序使用）
    container
        .order
        .get_mut()
        .expect("order must be mutable during creation")
        .push(name.to_string());

    Ok(())
}

// =============================================================================
// 初始化与容器级生命周期批次
// =============================================================================

/// Initializes a single component
///
/// Called immediately after [`create_one`] (init semantics: executed right after injection completes,
/// corresponding to Spring `@PostConstruct`). init is executed using the temporarily-remove pattern:
/// the processor's ownership is taken out first (releasing the borrow of the repository's freeze
/// cell), so that during the await the init callback can read the container (the poll-segment guard
/// lets the assembly task itself through; the write-side borrow is held by the temporarily-remove
/// pattern and does not cross the await, so reads and writes never overlap), and the processor is
/// inserted back afterwards.
///
/// ---
///
/// 初始化单个组件
///
/// 在 [`create_one`] 之后立即调用（init 语义：注入完成后即执行，对应 Spring
/// `@PostConstruct`）。采用 temporarily remove 模式执行 init：先取出处理器
/// 所有权（释放对仓库冻结单元的借用），await 期间 init 回调可读容器
/// （poll 段守卫放行装配任务自身；写侧借用经 temporarily remove 不跨 await，
/// 读写不重叠），完成后插回。
async fn init_one(container: &ComponentContainer, name: &str) -> anyhow::Result<()> {
    let mut processor = container
        .repository
        .get_mut()
        .expect("repository must be mutable during init")
        .remove(name)
        .ok_or_else(|| anyhow!("Component '{}' not found in repository", name))?;

    let init_result = processor
        .init()
        .await
        .with_context(|| format!("Failed to init component: {}", name));
    container
        .repository
        .get_mut()
        .expect("repository must be mutable during init")
        .insert(name.to_string(), processor);
    init_result?;

    tracing::debug!("Component initialized: {}", name);
    Ok(())
}

/// Resolves the container-level lifecycle implementation registered for the component type by
/// component key
///
/// Three steps: fetch the processor from the repository -> look up the lifecycle index by the
/// processor's concrete type -> the accessor restores the type-erased instance to
/// `Arc<dyn ComponentLifecycle>`. Returns `None` when the component does not exist or that type has
/// no registered lifecycle implementation (both are treated as "no callback").
/// This is a synchronous function: the repository read guard is narrowed to the function scope and
/// does not cross an await (callbacks may query the container again), so temporarily-remove is not
/// needed.
///
/// ---
///
/// 按组件 key 还原该组件类型注册的容器级生命周期实现
///
/// 三步：仓库取处理器 → 按处理器具体类型查生命周期索引 → accessor 将
/// 类型擦除实例还原为 `Arc<dyn ComponentLifecycle>`。组件不存在或该类型
/// 未注册生命周期实现时返回 `None`（均按“无回调”处理）。
/// 同步函数：repository 读守卫在函数内作用域收窄、不跨 await
/// （回调内可能再次查询容器），无需 temporarily remove。
fn resolve_lifecycle(
    container: &ComponentContainer,
    lifecycle_index: &HashMap<TypeId, Vec<&'static LifecycleRegistration>>,
    key: &ComponentKey,
) -> Option<Arc<dyn ComponentLifecycle>> {
    let processor = container.repository.get()?.get(key)?;
    // 声明类型：切面代理下仍是原类型 T，生命周期注册按 T 登记
    let regs = lifecycle_index.get(&processor.declared_type_id())?;
    let arc_any = processor.get_declared_inner_arc_any()?;
    regs.iter().find_map(|reg| (reg.accessor)(arc_any.clone()))
}

/// Phase three: the container-level after_all_ready batch (after all components have been created
/// and initialized)
///
/// Traverses in creation order; components that hit a [`LifecycleRegistration`] execute
/// `ComponentLifecycle::after_all_ready` (corresponding to Spring `SmartInitializingSingleton`).
/// The callback takes a shared reference (`&self`), and the repository read guard is narrowed to the
/// closure scope and does not cross an await (callbacks may query the container again), so
/// temporarily-remove is not needed.
/// A startup-phase callback failure is fail-fast.
///
/// ---
///
/// 阶段三：容器级 after_all_ready 批次（全部组件创建与初始化完成后）
///
/// 按创建顺序正序遍历，命中 [`LifecycleRegistration`]
/// 的组件执行 `ComponentLifecycle::after_all_ready`（对应 Spring
/// `SmartInitializingSingleton`）。
/// 回调为共享引用（`&self`），repository 读守卫在闭包内作用域收窄、
/// 不跨 await（回调内可能再次查询容器），无需 temporarily remove。
/// 启动期回调失败 fail-fast。
async fn run_after_all_ready(container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
    let lifecycle_index = build_lifecycle_index();
    if lifecycle_index.is_empty() {
        return Ok(());
    }

    let sorted_keys: Vec<ComponentKey> = container.order.get().cloned().unwrap_or_default();

    for key in &sorted_keys {
        if let Some(lifecycle) = resolve_lifecycle(container, &lifecycle_index, key) {
            lifecycle
                .after_all_ready(container)
                .await
                .with_context(|| format!("Failed to run after_all_ready for component: {}", key))?;
        }
    }

    Ok(())
}

/// Container-level before_destroy batch (executed before the destruction loop and before the global
/// caches are cleared)
///
/// Executed as a batch in reverse creation order (the same order as destroy): at this point all beans
/// are alive and the global caches are complete, so callbacks can resolve any dependency (including
/// dependents — since destroy runs in reverse order, a component's own destroy callback runs after
/// its dependents have already been destroyed, a restriction this batch does not have).
/// A shutdown-phase callback failure is only logged and does not interrupt the destruction flow.
///
/// ---
///
/// 容器级 before_destroy 批次（销毁循环前、全局缓存清空前执行）
///
/// 按创建顺序逆序批次执行（与 destroy 顺序一致）：此时全部 bean 存活、
/// 全局缓存完整，回调内可解析任意依赖（含依赖者——destroy 逆序执行时
/// 组件自身的 destroy 回调执行前依赖者已被销毁，本批次无此限制）。
/// 关闭期回调失败仅记日志，不中断销毁流程。
async fn run_before_destroy(container: &Arc<ComponentContainer>, sorted_keys: &[ComponentKey]) {
    let lifecycle_index = build_lifecycle_index();
    if lifecycle_index.is_empty() {
        return;
    }

    for key in sorted_keys.iter().rev() {
        if let Some(lifecycle) = resolve_lifecycle(container, &lifecycle_index, key)
            && let Err(e) = lifecycle.before_destroy(container).await
        {
            tracing::error!(
                "Error running before_destroy for component '{}': {:?}",
                key,
                e
            );
        }
    }
}

// =============================================================================
// trait object 缓存填充与事件发布器收集
// =============================================================================

/// Populates the trait object cache and instance name indexes for the given component
///
/// Uses the implementation type registration index (`impl_registration_index`, a startup-built local
/// snapshot) to look up the matching registrations directly by the component's concrete type
/// (one-to-many: one component type may register several trait implementations), converts
/// `Arc<ConcreteType>` into `Arc<dyn Injectable>` through the accessor, and stores it in the
/// container's `trait_obj_cache` keyed by **(trait_type_id, component instance name)**.
///
/// Synchronously populates two runtime instance name indexes:
/// - `type_instance_names`: the type dimension (mandatory after each component is created)
/// - `trait_instance_names`: the trait dimension (populated when an accessor matches)
///
/// The component instance name is used as the cache key (rather than the TraitImplRegistration name),
/// ensuring that multiple instances of the same concrete type (such as same-type components with
/// different names created through a provider) each have their own cache entry.
///
/// ---
///
/// 为指定组件填充 trait object 缓存与实例名索引
///
/// 通过实现类型注册索引（`impl_registration_index`，启动期构建的局部快照）
/// 按组件具体类型直接查询匹配的注册项（一对多：一个组件类型可注册多个 trait 实现），
/// 通过 accessor 将 `Arc<ConcreteType>` 转换为 `Arc<dyn Injectable>`，
/// 以 **(trait_type_id, 组件实例名)** 为 key 存入容器的 `trait_obj_cache`。
///
/// 同步填充两个运行时实例名索引：
/// - `type_instance_names`：类型维度（每个组件 create 后必填）
/// - `trait_instance_names`：trait 维度（accessor 命中时填充）
///
/// 使用组件实例名作为 cache key（而非 TraitImplRegistration 名称），
/// 确保同一具体类型的多个实例（如通过 provider 创建的同类型不同名称组件）
/// 各自拥有独立的 cache 条目。
fn populate_trait_obj_cache(
    container: &ComponentContainer,
    key: &ComponentKey,
    impl_registration_index: &HashMap<TypeId, Vec<&'static TraitImplRegistration>>,
) -> anyhow::Result<()> {
    let processor = container
        .repository
        .get()
        .and_then(|r| r.get(key))
        .ok_or_else(|| anyhow::anyhow!("Component '{}' not found in repository", key))?;

    // 获取类型擦除的 Arc
    let arc_any = match processor.get_inner_arc_any() {
        Some(a) => a,
        None => return Err(anyhow::anyhow!("Component '{}' not created", key)), // 还未 create，不可能发生，直接报错
    };

    // 组件具体类型取自实例本身（`ComponentProcessor::type_id()`）
    let component_type_id = ComponentProcessor::type_id(&**processor);
    let component_instance_name = key;

    // 1. 填充类型维度索引：具体类型 → 全部实例名
    {
        let names_entry = container
            .type_instance_names
            .get_mut()
            .expect("type_instance_names must be mutable during creation")
            .entry(component_type_id)
            .or_default();
        if !names_entry.contains(component_instance_name) {
            names_entry.push(component_instance_name.clone());
        }
    }

    // 2. 按实现类型索引查询匹配的 trait 实现注册，填充 trait 缓存与 trait 维度索引
    if let Some(regs) = impl_registration_index.get(&component_type_id) {
        for reg in regs {
            if let Some(entry) = (reg.accessor)(arc_any.clone()) {
                // cache key: (trait_type_id, 组件实例名)
                let cache_key = (reg.trait_type_id, component_instance_name.clone());
                container
                    .trait_obj_cache
                    .get_mut()
                    .expect("trait_obj_cache must be mutable during creation")
                    .insert(cache_key, entry);
                {
                    let names_entry = container
                        .trait_instance_names
                        .get_mut()
                        .expect("trait_instance_names must be mutable during creation")
                        .entry(reg.trait_type_id)
                        .or_default();
                    if !names_entry.contains(component_instance_name) {
                        names_entry.push(component_instance_name.clone());
                    }
                }
                tracing::debug!(
                    "Registered trait object: instance '{}' as trait TypeId={:?}",
                    component_instance_name,
                    reg.trait_type_id
                );
            }
        }
    }
    Ok(())
}
