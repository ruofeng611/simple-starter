//! # Component definition extension surface
//!
//! Definition-phase extension points: plugins register [`DefinitionTransformer`] implementations
//! during the `assemble` phase, and the loader applies them to the collected component definitions
//! before condition filtering and installation. Transformers see metadata only (name, declared
//! type, dependency declarations, condition, constructor factory) plus the merged configuration;
//! they never see instances or the container.
//!
//! Pipeline position: collect inventory definitions -> apply transformers -> verify name uniqueness
//! and install processors into the repository -> condition filtering -> build the graph ->
//! create/initialize. Definitions added, removed or replaced by transformers therefore take part in
//! the dependency graph, topological sort, cycle detection and fail-fast checks exactly like
//! inventory components.
//!
//! ---
//!
//! # 组件定义扩展面
//!
//! 定义期扩展点：插件在 `assemble` 阶段注册 [`DefinitionTransformer`]，加载器在条件过滤
//! 与安装之前对收集到的组件定义依次应用。转换器只见元数据（名字、声明类型、依赖声明、条件、
//! 构造器工厂）与合并后的配置，看不到实例与容器。
//!
//! 流水线位置：收集 inventory 定义 → 应用转换器 → 名称唯一校验并安装处理器入仓库 →
//! 条件过滤 → 建图 → 创建/初始化。因此转换器新增、移除或替换的定义与 inventory 组件同权，
//! 同样参与依赖图、拓扑排序、环检测与 fail-fast 校验。

use super::ComponentProcessor;
use crate::model::condition::ComponentCondition;
use anyhow::Context;
use std::any::TypeId;
use std::sync::Arc;
use toml::Value;

/// Component constructor factory signature
///
/// Returns a type-erased component processor. Unlike the static factory function pointer used by
/// compile-time registration, this signature is a boxed closure so that dynamically generated
/// definitions can capture per-instance data (names, connection strings, config snapshots) when
/// building the processor.
///
/// ---
///
/// 组件构造器工厂签名
///
/// 返回类型擦除的组件处理器。与编译期注册使用的静态工厂函数指针不同，
/// 此处为装箱闭包，使动态生成的定义在构建处理器时可以捕获每实例数据
/// （名称、连接串、配置快照等）。
pub type ComponentConstructor = Arc<dyn Fn() -> Box<dyn ComponentProcessor> + Send + Sync>;

/// Component definition (metadata + constructor factory), the transformable unit of the assembly
/// phase
///
/// ---
///
/// 组件定义（元数据 + 构造器工厂），装配期的可变换单元
pub struct ComponentDefinition {
    /// Globally unique component name (across concrete types)
    ///
    /// ---
    ///
    /// 组件名（全局唯一，含跨具体类型）
    pub name: String,
    /// Declared component type (the concrete type the constructor produces)
    ///
    /// Required so definition-phase features (aspect target resolution) can match by type without
    /// constructing processors. Install validates it against the processor's declared type.
    ///
    /// ---
    ///
    /// 声明类型（构造器产出的具体类型）
    ///
    /// 必填：定义期能力（切面目标反查）无需构造处理器即可按类型匹配；安装期会与处理器的
    /// 声明类型做一致性校验。
    pub component_type_id: TypeId,
    /// Name dependencies (component name list), used to build graph edges
    ///
    /// ---
    ///
    /// 名称依赖（组件名列表），用于构建图边
    pub dependencies: Vec<String>,
    /// Trait dependencies (`TypeId::of::<dyn Trait>()`), expanded into all implementing instances
    ///
    /// ---
    ///
    /// trait 依赖（`TypeId::of::<dyn Trait>()`），建图时展开为全部实现实例
    pub trait_dependencies: Vec<TypeId>,
    /// Concrete type dependencies, expanded into all instances of that type
    ///
    /// ---
    ///
    /// 具体类型依赖，建图时展开为该类型的全部实例
    pub type_dependencies: Vec<TypeId>,
    /// Condition declaration: `None` means unconditional. Inventory definitions are evaluated lazily
    /// at collection time; dynamically generated definitions supply the value directly.
    ///
    /// ---
    ///
    /// 条件声明：`None` 表示无条件。inventory 定义在收集期惰性求值；
    /// 动态生成的定义直接提供条件值。
    pub condition: Option<ComponentCondition>,
    /// Constructor factory
    ///
    /// ---
    ///
    /// 构造器工厂
    pub constructor: ComponentConstructor,
}

impl ComponentDefinition {
    /// Creates a definition for a concrete component type
    ///
    /// ---
    ///
    /// 为具体组件类型创建定义
    pub fn new<T: 'static>(name: impl Into<String>, constructor: ComponentConstructor) -> Self {
        Self::new_with_type_id(name, TypeId::of::<T>(), constructor)
    }

    /// Creates a definition with an explicit declared type
    ///
    /// ---
    ///
    /// 以显式声明类型创建定义
    pub fn new_with_type_id(
        name: impl Into<String>,
        component_type_id: TypeId,
        constructor: ComponentConstructor,
    ) -> Self {
        Self {
            name: name.into(),
            component_type_id,
            dependencies: Vec::new(),
            trait_dependencies: Vec::new(),
            type_dependencies: Vec::new(),
            condition: None,
            constructor,
        }
    }

    /// Appends a name dependency (chainable)
    ///
    /// ---
    ///
    /// 追加名称依赖（链式）
    pub fn depends_on(mut self, name: impl Into<String>) -> Self {
        self.dependencies.push(name.into());
        self
    }

    /// Appends a concrete type dependency (chainable)
    ///
    /// ---
    ///
    /// 追加具体类型依赖（链式）
    pub fn depends_on_type<T: 'static>(mut self) -> Self {
        self.type_dependencies.push(TypeId::of::<T>());
        self
    }

    /// Appends a trait dependency (pass `dyn Trait`, chainable)
    ///
    /// ---
    ///
    /// 追加 trait 依赖（传 `dyn Trait`，链式）
    pub fn depends_on_trait<T: ?Sized + 'static>(mut self) -> Self {
        self.trait_dependencies.push(TypeId::of::<T>());
        self
    }
}

/// Mutable definition set handed to [`DefinitionTransformer::apply`]
///
/// Order is preserved (inventory collection order, then transformer additions). Duplicate names are
/// rejected later during installation with the standard duplicate-name error, so a transformer that
/// accidentally adds an existing name fails startup before any component is created.
///
/// ---
///
/// 传给 [`DefinitionTransformer::apply`] 的可变定义集
///
/// 保留插入顺序（inventory 收集顺序 + 转换器追加顺序）。重名在安装阶段按标准
/// 重名错误拒绝，因此转换器误加已存在的名字会在任何组件创建之前启动失败。
pub struct DefinitionSet {
    entries: Vec<ComponentDefinition>,
}

impl DefinitionSet {
    pub(crate) fn from_definitions(entries: Vec<ComponentDefinition>) -> Self {
        Self { entries }
    }

    pub(crate) fn into_definitions(self) -> Vec<ComponentDefinition> {
        self.entries
    }

    /// Appends a definition
    ///
    /// ---
    ///
    /// 追加一个定义
    pub fn add(&mut self, definition: ComponentDefinition) {
        self.entries.push(definition);
    }

    /// Removes and returns the definition with the given name
    ///
    /// ---
    ///
    /// 移除并返回指定名称的定义
    pub fn remove(&mut self, name: &str) -> Option<ComponentDefinition> {
        let index = self.entries.iter().position(|def| def.name == name)?;
        Some(self.entries.remove(index))
    }

    /// Returns the definition with the given name
    ///
    /// ---
    ///
    /// 获取指定名称的定义
    pub fn get(&self, name: &str) -> Option<&ComponentDefinition> {
        self.entries.iter().find(|def| def.name == name)
    }

    /// Returns a mutable reference to the definition with the given name
    ///
    /// ---
    ///
    /// 获取指定名称定义的可变引用
    pub fn get_mut(&mut self, name: &str) -> Option<&mut ComponentDefinition> {
        self.entries.iter_mut().find(|def| def.name == name)
    }

    /// Returns whether a definition with the given name exists
    ///
    /// ---
    ///
    /// 判断指定名称的定义是否存在
    pub fn contains(&self, name: &str) -> bool {
        self.entries.iter().any(|def| def.name == name)
    }

    /// Iterates over all definitions in insertion order
    ///
    /// ---
    ///
    /// 按插入顺序遍历全部定义
    pub fn iter(&self) -> impl Iterator<Item = &ComponentDefinition> {
        self.entries.iter()
    }

    /// Returns the number of definitions
    ///
    /// ---
    ///
    /// 返回定义数量
    pub fn len(&self) -> usize {
        self.entries.len()
    }

    /// Returns whether the set is empty
    ///
    /// ---
    ///
    /// 判断定义集是否为空
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty()
    }
}

/// Definition transformer (definition-phase extension point)
///
/// Registered by plugins during `assemble` (through [`DefinitionTransformerRegistry`]) and applied
/// by the loader after collection, before condition filtering. Implementations only manipulate
/// metadata: they cannot query the container or component instances, and they should use the merged
/// configuration to decide what to generate instead of assigning configuration-dependent conditions.
///
/// Transformers run in ascending [`order`](Self::order); ties keep registration order (which follows
/// plugin topological order). The whole set is applied once — a transformer must not rely on another
/// transformer observing its additions in a later pass.
///
/// ---
///
/// 定义转换器（定义期扩展点）
///
/// 由插件在 `assemble` 阶段经 [`DefinitionTransformerRegistry`] 注册，加载器在收集之后、
/// 条件过滤之前应用。实现只能操作元数据：不能查询容器或组件实例；配置驱动的生成/禁用
/// 应在转换器内依据合并后的配置直接决定，而不是挂配置相关的条件。
///
/// 转换器按 [`order`](Self::order) 升序执行，相同 order 保持注册顺序（即插件拓扑序）。
/// 整集只应用一遍——转换器不能依赖"另一个转换器在后续轮次看到自己的产出"。
pub trait DefinitionTransformer: Send + Sync {
    /// Unique transformer name (used for duplicate detection and error context)
    ///
    /// ---
    ///
    /// 转换器唯一名称（用于重名检测与错误上下文）
    fn name(&self) -> &'static str;

    /// Execution order (ascending; ties keep registration order)
    ///
    /// ---
    ///
    /// 执行顺序（升序；相同值保持注册顺序）
    fn order(&self) -> i32 {
        0
    }

    /// Applies the transformation to the definition set
    ///
    /// ---
    ///
    /// 对定义集应用变换
    fn apply(&self, definitions: &mut DefinitionSet, config: &Value) -> anyhow::Result<()>;
}

/// Registry of definition transformers (pre-installed empty by the core before the plugin `assemble` phase
/// and taken out by the core before component loading)
///
/// ---
///
/// 定义转换器注册表（核心在插件 `assemble` 前预置空实例，在组件加载前取走）
#[derive(Default)]
pub struct DefinitionTransformerRegistry {
    transformers: Vec<Box<dyn DefinitionTransformer>>,
}

impl DefinitionTransformerRegistry {
    /// Registers a transformer; a duplicate name is rejected
    ///
    /// ---
    ///
    /// 注册转换器；名称重复时拒绝
    pub fn register(&mut self, transformer: Box<dyn DefinitionTransformer>) -> anyhow::Result<()> {
        if self
            .transformers
            .iter()
            .any(|existing| existing.name() == transformer.name())
        {
            return Err(anyhow::anyhow!(
                "Duplicate definition transformer name detected: '{}'",
                transformer.name()
            ));
        }
        self.transformers.push(transformer);
        Ok(())
    }

    /// Applies all transformers in ascending order (stable by registration order), logging one INFO
    /// receipt per transformer
    ///
    /// ---
    ///
    /// 按升序应用全部转换器（稳定保持注册顺序），每个转换器输出一条 INFO 回执
    pub(crate) fn apply_all(
        &self,
        definitions: &mut DefinitionSet,
        config: &Value,
    ) -> anyhow::Result<()> {
        let mut ordered: Vec<&dyn DefinitionTransformer> =
            self.transformers.iter().map(|t| t.as_ref()).collect();
        ordered.sort_by_key(|transformer| transformer.order());

        for transformer in ordered {
            transformer.apply(definitions, config).with_context(|| {
                format!("Definition transformer '{}' failed", transformer.name())
            })?;
            tracing::info!(
                "Definition transformer applied: [{}] (definitions: {})",
                transformer.name(),
                definitions.len()
            );
        }
        Ok(())
    }
}
