//! # Scheduled Job Registration
//!
//! Job descriptors are collected through `inventory` at compile time, read in by the plugin during the finalize
//! phase, and turned into scheduling tasks.
//!
//! ---
//!
//! # 定时任务注册物
//!
//! 任务描述在编译期经 `inventory` 收集，收尾期由插件读入并构建调度任务。

use simple_starter_core::{BoxFuture, ComponentContainer, ComponentError};
use std::sync::Arc;

/// The job body for a single invocation.
///
/// Captured once the target instance has been resolved during assembly; the container is no longer queried when the
/// job fires.
///
/// ---
///
/// 单次触发的任务体
///
/// 构建期解析目标实例后捕获，触发期不再查询容器。
pub type CronRunner = Box<dyn Fn() -> BoxFuture<()> + Send + Sync>;

/// Job body factory.
///
/// Receives the component container: jobs that need a component instance resolve and capture it here, and a failed
/// resolution propagates upwards and surfaces at startup; jobs that do not depend on components ignore the parameter.
///
/// ---
///
/// 任务体构建函数
///
/// 接收组件容器：需要组件实例的任务在此解析并捕获，解析失败向上传播，
/// 启动期即暴露；不依赖组件的任务忽略该参数。
pub type CronRunnerFactory = fn(&Arc<ComponentContainer>) -> Result<CronRunner, ComponentError>;

/// Scheduled job registration.
///
/// ---
///
/// 定时任务注册物
pub struct CronJob {
    /// Unique job name (also used as the configuration key).
    ///
    /// ---
    ///
    /// 任务唯一名称（兼作配置键）
    pub name: &'static str,
    /// Default cron expression (six-field, second-level, e.g. `"*/5 * * * * *"`).
    ///
    /// ---
    ///
    /// cron 表达式默认值（秒级六段，如 `"*/5 * * * * *"`）
    pub default_expr: Option<&'static str>,
    /// Default fixed interval (e.g. `"30s"`).
    ///
    /// Mutually exclusive with [`CronJob::default_expr`]; exactly one of the two must be provided.
    ///
    /// ---
    ///
    /// 固定间隔默认值（如 `"30s"`）
    ///
    /// 与 [`CronJob::default_expr`] 互斥，二者必须且只能提供一个。
    pub default_every: Option<&'static str>,
    /// Job body factory.
    ///
    /// ---
    ///
    /// 任务体构建函数
    pub factory: CronRunnerFactory,
}

// 自动收集定时任务
inventory::collect!(CronJob);
