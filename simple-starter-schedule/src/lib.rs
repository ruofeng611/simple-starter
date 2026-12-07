//! # Scheduled Job Plugin
//!
//! > **Experimental status and unsafe boundaries**
//! >
//! > - This is an experimental 0.x release; the public API may change in breaking ways.
//! > - Trait injection relies on the current Rust fat-pointer layout (not a language guarantee, nor a stable ABI); run the test suite before upgrading the compiler.
//! > - The recovered vtable is valid only inside the current process; never persist it or pass it across processes.
//!
//! Registers scheduled jobs declaratively and drives them autonomously:
//!
//! - `#[cron_job]` applies to a parameterless `async fn`, while `#[scheduled]` applies to a component `impl` block
//!   (methods annotated with `#[cron_job(...)]` inside that block become job bodies); both register job descriptors at
//!   compile time, which are collected through `inventory`;
//! - During the finalize phase [`SchedulePlugin`] reads the configuration and the job descriptors, parses the trigger
//!   rules, resolves the target component instances, and registers the scheduling tasks with the application's
//!   background task factory;
//! - The framework starts and quiesces the scheduling tasks uniformly (cancel → grace period → forced abort), so a job
//!   body can safely hold component instances and its references are guaranteed to be released before the components
//!   are destroyed.
//!
//! Configuration keys:
//!
//! - `[app] timezone`: the time zone used to compute trigger instants (`local` by default, or `+HH:MM` / `-HH:MM`);
//!   it shares the same offset as the log timestamps;
//! - `[cron] shutdown_grace_ms`: the grace period in milliseconds to wait for in-flight jobs on shutdown; defaults to 5000;
//! - `[cron.jobs."<job name>"]`: per-job overrides; `expr` / `every` override the trigger rule declared on the macro
//!   (a complete replacement that is never merged with the macro defaults), and `enabled = false` disables that job.
//!
//! Trigger rules follow the merged global configuration (both the profile-layered configuration and the user default
//! configuration may override them); unregistered job names, invalid trigger rules, and providing both `expr` and
//! `every` all fail at startup. See the crate README for the complete documentation (job shapes, naming rules,
//! runtime semantics, logging and troubleshooting).
//!
//! ---
//!
//! # 定时任务插件
//!
//! > **实验性与 unsafe 边界**
//! >
//! > - 当前为 0.x 实验性版本，公开 API 可能发生破坏性变更。
//! > - trait 注入依赖当前 Rust 的胖指针布局（非语言标准承诺，也不是稳定 ABI），升级编译器前请先运行测试。
//! > - 还原出的 vtable 仅在当前进程内有效，禁止持久化或跨进程传递。
//!
//! 以声明式方式注册定时任务并自主调度：
//!
//! - `#[cron_job]` 作用于无参 `async fn`，`#[scheduled]` 作用于组件 `impl` 块
//!   （块内带 `#[cron_job(...)]` 标记的方法成为任务体）；两者均在编译期注册任务描述，
//!   经 `inventory` 收集；
//! - 收尾期 [`SchedulePlugin`] 读入配置与任务描述，解析触发规则、解析目标组件实例，
//!   并把调度任务注册进应用的后台任务工厂；
//! - 调度任务由框架统一启动与收编（取消 → 宽限期 → 强制中止），任务体因此可
//!   安全持有组件实例，组件销毁前引用必然释放。
//!
//! 配置项：
//!
//! - `[app] timezone`：触发时刻计算时区（`local` 缺省，或 `+HH:MM` / `-HH:MM`），
//!   与日志时间戳共用同一偏移；
//! - `[cron] shutdown_grace_ms`：关闭时等待在飞任务结束的宽限期（毫秒），缺省 5000；
//! - `[cron.jobs."<任务名>"]`：单任务覆盖，`expr` / `every` 覆盖宏上写的触发规则
//!   （整体替换，不与宏默认值混用），`enabled = false` 关闭该任务。
//!
//! 触发规则以合并后的全局配置为准（profile 分层配置、用户默认配置均可覆盖）；
//! 未注册的任务名、非法触发规则、`expr` 与 `every` 同时给出都会在启动期报错。
//! 完整说明（任务形态、命名规则、运行语义、日志与排障）见 crate 的 README。

mod config;
mod job;
mod plugin;
mod scheduler;
mod trigger;

pub use job::{CronJob, CronRunner, CronRunnerFactory};
pub use plugin::SchedulePlugin;

// 定时任务宏重导出（依赖方无需直接依赖 simple-starter-macro）
pub use simple_starter_macro::{cron_job, scheduled};
