//! 插件在 `finalize` 阶段失败时，已完成 `assemble` 的插件仍应在 `Drop -> shutdown`
//! 时按逆序执行 `shutdown_hook`。

use async_trait::async_trait;
use simple_starter_core::{AppContext, Application, Plugin, anyhow};
use std::sync::Mutex;

static EVENTS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn record(event: &'static str) {
    EVENTS.lock().unwrap().push(event);
}

struct HealthyPlugin;

#[async_trait]
impl Plugin for HealthyPlugin {
    fn name(&self) -> &'static str {
        "HealthyPlugin"
    }

    async fn shutdown_hook(&mut self) -> anyhow::Result<()> {
        record("healthy.shutdown");
        Ok(())
    }
}

struct FailingFinalizePlugin;

#[async_trait]
impl Plugin for FailingFinalizePlugin {
    fn name(&self) -> &'static str {
        "FailingFinalizePlugin"
    }

    fn dependencies(&self) -> &[&'static str] {
        &["HealthyPlugin"]
    }

    async fn finalize(&mut self, _ctx: &mut AppContext) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("intentional finalize failure"))
    }

    async fn shutdown_hook(&mut self) -> anyhow::Result<()> {
        record("failing.shutdown");
        Ok(())
    }
}

#[test]
fn runs_shutdown_hooks_for_assembled_plugins_when_finalize_fails() {
    Application::new()
        .register_plugin(HealthyPlugin)
        .register_plugin(FailingFinalizePlugin)
        .set_main_loop_hook(drop)
        .run();

    assert_eq!(
        *EVENTS.lock().unwrap(),
        vec!["failing.shutdown", "healthy.shutdown"],
        "finalize 失败时已完成装配的插件应逆序触发 shutdown_hook"
    );
}
