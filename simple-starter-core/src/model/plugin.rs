//! # Plugin Trait
//!
//! Allows extending system capabilities. The plugin lifecycle is divided into three phases by
//! responsibility (all executed in plugin topological order):
//!
//! 1. `assemble` (assembly phase): before components are loaded, used to assemble extension
//!    registries. In this phase a plugin **is granted only the extension storage** (`Extensions`) —
//!    components have not been created yet and the background task factory registration window is not
//!    open, so the component container, global configuration, and task factories are all invisible.
//! 2. `components_ready` (component ready phase): after all components have been created and
//!    initialized, used to obtain component instances, inject plugin collaboration structures, and
//!    perform post-startup configuration of components.
//! 3. `finalize` (finalization phase): after all plugins have finished collaborating, used to
//!    consume extension registries and build and start services.
//!
//! The assembly phase collaborates through [`crate::Extensions`] (only the extension surface is
//! granted), while the ready and finalization phases access runtime resources through the
//! [`AppContext`] collaboration surface (component container, global configuration, extension
//! storage, task factory registrar); build-time resources (plugin registration, runtime factory,
//! hooks, etc.) are available only on `Application` and are out of reach for plugins.
//!
//! ---
//!
//! # 插件 Trait
//!
//! 允许扩展系统功能。插件生命周期按职责划分为三个周期（均按插件拓扑顺序执行）：
//!
//! 1. `assemble`（装配期）：组件加载前，用于装配扩展注册表。此阶段插件**仅被授予
//!    扩展存储**（`Extensions`）——组件尚未创建、后台任务工厂注册窗口未开启，
//!    组件容器、全局配置与任务工厂均不可见。
//! 2. `components_ready`（组件就绪期）：组件全部创建并初始化完成后，用于获取组件实例、
//!    注入插件协作结构、执行组件启动后配置。
//! 3. `finalize`（收尾期）：所有插件协作完毕后，用于消费扩展注册表、构建并启动服务。
//!
//! 装配期经 [`crate::Extensions`] 协作（只授予扩展面），就绪期与收尾期经 [`AppContext`]
//! 协作面访问运行期资源（组件容器、全局配置、扩展存储、任务工厂注册器），
//! 构建期资源（插件注册、运行时工厂、钩子等）仅在 `Application` 上可用，
//! 插件不可触碰。

use crate::model::context::AppContext;
use crate::model::extensions::Extensions;
use async_trait::async_trait;
use toml::Value;

/// Plugin trait
///
/// ---
///
/// 插件 Trait
#[async_trait]
pub trait Plugin: Send {
    /// Unique plugin name
    ///
    /// ---
    ///
    /// 插件唯一名称
    fn name(&self) -> &'static str;

    /// Declares the names of other plugins this plugin depends on (used for the topological sort to
    /// guarantee initialization order)
    ///
    /// ---
    ///
    /// 声明依赖的其他插件名称（用于拓扑排序，确保初始化顺序）
    fn dependencies(&self) -> &[&'static str] {
        &[]
    }

    /// Provides the plugin's default configuration (merged into the global configuration)
    ///
    /// ---
    ///
    /// 提供插件的默认配置（将被合并到全局配置中）
    fn default_config(&self) -> Value {
        Value::Table(toml::value::Table::new())
    }

    /// Assembles the plugin
    ///
    /// The only window before components are loaded. In this phase a plugin is granted only the
    /// extension storage: it puts its extension registries into [`crate::Extensions`] here so that
    /// other plugins can keep filling them (for example, a dependent plugin validating a registry).
    /// The component container (components not yet created), the global configuration, and the task
    /// factory registration are all invisible in this phase — when component instances or background
    /// task registration are needed, defer them to `components_ready` / `finalize`.
    ///
    /// ---
    ///
    /// 装配插件
    ///
    /// 组件加载前的唯一窗口。此阶段插件仅被授予扩展存储：在此处将本插件的
    /// 扩展注册表放入 [`crate::Extensions`]，供其他插件继续填充（如依赖插件的注册表校验）。
    /// 组件容器（尚未创建组件）、全局配置与任务工厂注册在本阶段不可见——
    /// 需要组件实例或注册后台任务时，应推迟到 `components_ready` / `finalize`。
    async fn assemble(&mut self, _extensions: &mut Extensions) -> anyhow::Result<()> {
        Ok(())
    }

    /// Component ready hook (optional)
    ///
    /// Called in topological order after the component repository has been loaded (create + init)
    /// and before `finalize`. At this point components are finalized, which makes it suitable for
    /// obtaining component instances (including default implementations and user overrides added by
    /// conditional registration) and for building plugin collaboration structures that depend on
    /// components (such as middleware state).
    ///
    /// ---
    ///
    /// 组件就绪钩子（可选）
    ///
    /// 在组件仓库加载（create + init）完成后、`finalize` 之前按拓扑顺序调用。
    /// 此时组件已定型，适合获取组件实例（含条件注册的默认实现与用户覆盖）、
    /// 构建依赖组件的插件协作结构（如中间件状态）。
    async fn components_ready(&mut self, _ctx: &mut AppContext) -> anyhow::Result<()> {
        Ok(())
    }

    /// Finalization hook (optional)
    ///
    /// Called in topological order after all plugins have completed both `assemble` and
    /// `components_ready`. Suitable for consuming extension registries already filled by other
    /// plugins and for building and starting services.
    ///
    /// ---
    ///
    /// 收尾钩子（可选）
    ///
    /// 在所有插件的 `assemble` 与 `components_ready` 都执行完毕后，按拓扑顺序调用。
    /// 适合消费由其他插件填充完毕的扩展注册表、构建并启动服务。
    async fn finalize(&mut self, _ctx: &mut AppContext) -> anyhow::Result<()> {
        Ok(())
    }

    /// Optional shutdown hook
    ///
    /// Called when the application exits, in the reverse order of initialization.
    ///
    /// ---
    ///
    /// 可选的关闭钩子
    ///
    /// 应用退出时，按照初始化相反的顺序调用。
    async fn shutdown_hook(&mut self) -> anyhow::Result<()> {
        Ok(())
    }

    /// Whether to print the standard lifecycle logs
    ///
    /// ---
    ///
    /// 是否打印标准的生命周期日志
    fn should_log(&self) -> bool {
        true
    }
}
