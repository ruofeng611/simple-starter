//! # Application Core Framework
//!
//! > **Experimental status**
//! >
//! > - This is currently a 0.x experimental release; the public API may change in breaking ways.
//!
//! This crate provides a framework for building complex Rust applications, covering configuration management, the plugin system, the component model, and other core capabilities.
//! It aims to simplify application startup, lifecycle management, and dependency injection.
//!
//! ## Main Features
//!
//! - **Unified configuration**: Layered configuration through TOML files. Automatically merges the default configuration, plugin default configuration, the user main configuration (`application.toml`), and the environment profile configuration (`application-dev.toml`).
//! - **Plugin system**: Defines the `Plugin` trait and supports modular extension of application features. The framework automatically handles inter-plugin dependencies (topological sort) and initialization order.
//! - **Component model**: Automatic registration based on the `inventory` macro. Supports component dependency injection, lifecycle management (create -> initialize -> destroy), and dependency-based startup ordering.
//! - **Definition extension**: Plugins register `DefinitionTransformer`s during `assemble` to add, remove or replace component definitions before condition filtering and creation.
//! - **Runtime management**: Wraps the Tokio runtime and automatically chooses a single-threaded or multi-threaded runtime according to configuration. Supports CLI mode and GUI mode where the main loop takes over the main thread.
//! - **Logging system**: Integrates the `tracing` ecosystem, supports console output and rotating file logs, and is flexibly configurable.
//!
//! ## Module Structure
//!
//! - `model`: Domain model layer (components, container, plugins, context, conditions, extension storage)
//! - `loaders`: Assembly process layer (startup-time flows such as configuration loading; component assembly is aggregated with the component model)
//! - `utils`: Utility layer (public utilities `core_util` and internal utilities `inner_util`)
//! - `application`: Application orchestration layer (Application startup/shutdown flow)
//! - `event`: Event system
//!
//! ---
//!
//! # 应用核心框架
//!
//! > **实验性状态**
//! >
//! > - 当前为 0.x 实验性版本，公开 API 可能发生破坏性变更。
//!
//! 本 crate 提供了一个用于构建复杂 Rust 应用程序的框架，包含配置管理、插件系统、组件模型等核心功能。
//! 旨在简化应用程序的启动流程、生命周期管理和依赖注入。
//!
//! ## 主要特性
//!
//! - **统一配置**: 通过 TOML 文件进行分层配置。支持默认配置、插件默认配置、用户主配置 (`application.toml`) 以及环境 Profile 配置 (`application-dev.toml`) 的自动合并。
//! - **插件系统**: 定义 `Plugin` trait，支持模块化扩展应用功能。框架会自动处理插件间的依赖关系（拓扑排序）和初始化顺序。
//! - **组件模型**: 基于 `inventory` 宏实现自动注册。支持组件的依赖注入、生命周期管理（创建 -> 初始化 -> 销毁）和基于依赖关系的启动顺序控制。
//! - **定义扩展**: 插件在 `assemble` 阶段注册 `DefinitionTransformer`，在条件过滤与创建前新增、移除或替换组件定义。
//! - **运行时管理**: 封装 Tokio 运行时，根据配置自动选择单线程或多线程运行时。支持 CLI 模式和接管主线程的 GUI 模式。
//! - **日志系统**: 集成 `tracing` 生态，支持控制台输出和文件轮转日志，配置灵活。
//!
//! ## 模块结构
//!
//! - `model`：领域模型层（组件、容器、插件、上下文、条件、扩展存储）
//! - `loaders`：装配过程层（配置加载等启动期流程；组件装配随组件模型聚合）
//! - `utils`：工具层（公开工具 `core_util` 与内部工具 `inner_util`）
//! - `application`：应用编排层（Application 启动/关闭流程）
//! - `event`：事件系统

// 允许本 crate 内部宏展开代码经 `::simple_starter_core::...` 路径解析自身
// （crate 名字不在自身 extern prelude 中，需显式声明别名）
extern crate self as simple_starter_core;

// === 内部模块定义 ===

/// Domain model layer (definitions and intrinsic behavior of components, plugins, context, conditions, and extension storage)
///
/// ---
///
/// 领域模型层（组件/插件/上下文/条件/扩展存储的定义与自身行为）
mod model {
    pub(crate) mod component;
    pub(crate) mod condition;
    pub(crate) mod context;
    pub(crate) mod extensions;
    pub(crate) mod plugin;
}

/// Assembly process layer (startup-time flows such as configuration loading)
///
/// ---
///
/// 装配过程层（配置加载等启动期流程）
mod loaders {
    pub(crate) mod config_loader;
}

/// Utility layer (public utilities and internal utilities)
///
/// ---
///
/// 工具层（公开工具与内部工具）
mod utils {
    pub(crate) mod assembly_guard;
    pub(crate) mod core_util;
    pub(crate) mod freeze_cell;
    pub(crate) mod inner_util;
}

/// Main entry logic of the application (application orchestration layer)
///
/// ---
///
/// 应用程序主入口逻辑（应用编排层）
mod application;

/// Event system (Spring-style event publication/listening)
///
/// ---
///
/// 事件系统（Spring 风格事件发布/监听）
mod event {
    pub mod app_event;
    pub mod event_listener;
    pub mod event_publisher;
}

// === 公共导出 (Public API) ===
// 重新导出常用 crate 和核心结构，方便下游用户直接使用，无需并在 Cargo.toml 中重复引入基础库。

use std::future::Future;
use std::pin::Pin;

/// Boxed type for asynchronous futures
///
/// Used to return asynchronous tasks from trait objects or dynamic dispatch.
/// - `'a`: allows the future to borrow inputs (e.g. the component creation callback borrows the
///   container and configuration).
/// - `Pin<Box<...>>`: a future pinned at a fixed location on the heap.
/// - `Send`: allows moving across threads.
///
/// ---
///
/// 异步 Future 的装箱类型
///
/// 用于在 Trait 对象或动态分发中返回异步任务。
/// - `'a`: 允许 Future 借用入参（如组件创建回调借用容器与配置）。
/// - `Pin<Box<...>>`: 也就是堆上的固定位置 Future。
/// - `Send`: 允许跨线程移动。
pub type BoxFuture<'a, T> = Pin<Box<dyn Future<Output = T> + Send + 'a>>;

// 1. 基础依赖重导出
pub use anyhow; // 用于统一的 Result<T, anyhow::Error> 错误处理
pub use async_trait::async_trait; // 异步 trait 宏（切面宏展开与用户 trait 共用）
pub use toml; // 配置值类型（宏展开代码与用户配置访问使用）
pub use tracing; // 用于日志记录 (info!, error!, debug! 等)

/// Wrapper around `inventory::submit!` that isolates consumers from dependency-internal
/// `unexpected_cfgs` diagnostics in the macro expansion.
///
/// ---
///
/// 对 `inventory::submit!` 的包装，隔离依赖宏展开中与使用方无关的 `unexpected_cfgs` 诊断。
#[doc(hidden)]
#[macro_export]
macro_rules! submit {
    ($($value:tt)*) => {
        #[allow(unexpected_cfgs)]
        const _: () = {
            $crate::__private::__inventory_submit! { $($value)* }
        };
    };
}

// 2. 核心宏重导出（依赖方无需直接依赖 simple-starter-macro）
pub use simple_starter_macro::{
    component, configuration, event_listener, inject, injectable, lifecycle, provider, value,
};

// 3. 核心入口与工具
pub use application::Application; // 应用程序启动入口

// 4. 组件与插件系统
pub use model::component::ComponentContainer; // 组件容器（组件查询）
pub use model::component::ComponentWrapper; // 组件包装器
pub use model::component::{CreateFn, DestroyFn, InitFn}; // 组件生命周期函数签名
pub use model::context::AppContext; // 应用上下文（插件就绪/收尾期与钩子的协作面）
pub use model::context::global_context::{app_config, app_container}; // 全局上下文快照（无上下文传播场景的只读访问点；需 [app] enable_global_snapshot = true）
pub use model::extensions::Extensions; // 扩展存储（插件 assemble 阶段的唯一协作面）
pub use model::plugin::Plugin; // 插件 Trait

// 5. 配置查询（全局配置由 AppContext 持有，经 AppContext / create 回调分发）
pub use utils::core_util::{get_config_to_struct, get_config_value_by_path}; // 点分路径配置查询与反序列化

// 6. Trait object 注入支持
pub use model::component::Injectable; // 可注入 trait 的 super_trait

// 7. 容器级生命周期
pub use model::component::ComponentLifecycle;

// 8. 条件注册支持
pub use model::condition::{ComponentCondition, ConditionContext}; // 组件条件声明与评估上下文

// 9. 类型定义与错误扩展
pub use model::component::ComponentError; // 组件查询错误
pub use utils::core_util::LogExpectExt; // 扩展 Result/Option 的 log_expect 方法
pub use utils::core_util::TomlConfigError; // 配置读取错误

// 10. 事件系统
pub use event::app_event::AppEvent; // 事件标记 trait
pub use event::event_listener::EventListener; // 监听器 trait
pub use event::event_publisher::{EventPublisher, EventPublisherExt}; // 发布器 trait 与类型化便捷扩展

// 11. 组件定义扩展（插件装配期注册定义转换器，加载前塑形组件定义）
pub use model::component::ComponentProcessor; // 组件处理器 trait（代理/扩展插件实现）
pub use model::component::{
    ComponentConstructor, ComponentDefinition, DefinitionSet, DefinitionTransformer,
    DefinitionTransformerRegistry,
}; // 组件定义、定义集、转换器及装配期注册表

/// Macro-generated registrations and shared plumbing. Not part of the user-facing API.
///
/// ---
///
/// 宏生成的注册项与共用基础设施，不属于面向用户的公开 API。
#[doc(hidden)]
pub mod __private {
    pub use crate::event::app_event::{EventAdapterFn, EventListenerRegistration};
    pub use crate::event::event_listener::{AnyEventListener, TypedListenerAdapter};
    pub use crate::model::component::{
        ComponentProcessorFactory, LifecycleAccessorFn, LifecycleRegistration, PrimaryRegistration,
        TraitImplRegistration, TraitObjAccessorFn,
    };
    pub use inventory::submit as __inventory_submit;
}
