//! Schedule 插件运行时行为：宏注册的任务（自由函数 / 组件方法）按触发规则执行，
//! 配置可覆盖触发规则并禁用任务。

use simple_starter_core::toml::{Value, from_str};
use simple_starter_core::{Application, component};
use simple_starter_schedule::{SchedulePlugin, cron_job, scheduled};
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

static FREE_TICKS: AtomicUsize = AtomicUsize::new(0);
static COMPONENT_TICKS: AtomicUsize = AtomicUsize::new(0);
static DISABLED_TICKS: AtomicUsize = AtomicUsize::new(0);

/// 自由函数任务：宏上不声明触发规则，完全由 `[cron.jobs.free_tick]` 配置提供
#[cron_job]
async fn free_tick() {
    FREE_TICKS.fetch_add(1, Ordering::SeqCst);
}

/// 自由函数任务：配置中 `enabled = false`
#[cron_job(every = "200ms")]
async fn disabled_tick() {
    DISABLED_TICKS.fetch_add(1, Ordering::SeqCst);
}

#[component]
struct TickService;

#[scheduled]
impl TickService {
    /// 组件方法任务：默认每 200 毫秒触发
    #[cron_job(every = "200ms")]
    async fn component_tick(&self) {
        COMPONENT_TICKS.fetch_add(1, Ordering::SeqCst);
    }
}

#[test]
fn runs_registered_jobs_and_honors_config() {
    let config: Value = from_str(
        r#"
        [logger]
        level = "ERROR"

        [cron]
        shutdown_grace_ms = 200

        [cron.jobs.free_tick]
        every = "200ms"

        [cron.jobs.disabled_tick]
        enabled = false
        "#,
    )
    .unwrap();

    Application::new()
        .register_plugin(SchedulePlugin::new())
        .add_default_config(config)
        .set_main_loop_hook(|app| {
            // 200ms 间隔在约三轮触发时间后收尾，确保至少各执行一次
            std::thread::sleep(Duration::from_millis(700));
            drop(app);
        })
        .run();

    assert!(
        FREE_TICKS.load(Ordering::SeqCst) >= 1,
        "配置覆盖触发规则的任务应至少执行一次"
    );
    assert!(
        COMPONENT_TICKS.load(Ordering::SeqCst) >= 1,
        "组件方法任务应至少执行一次"
    );
    assert_eq!(
        DISABLED_TICKS.load(Ordering::SeqCst),
        0,
        "配置禁用的任务不应执行"
    );
}
