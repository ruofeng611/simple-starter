//! 插件在 `assemble` 阶段中途失败时，仅在它之前成功完成 `assemble` 的插件
//! 应触发 `shutdown_hook`，失败插件自身及后续未装配插件不应触发。

use async_trait::async_trait;
use simple_starter_core::{Application, Extensions, Plugin, anyhow};
use std::sync::Mutex;

static EVENTS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn record(event: &'static str) {
    EVENTS.lock().unwrap().push(event);
}

struct FirstPlugin;

#[async_trait]
impl Plugin for FirstPlugin {
    fn name(&self) -> &'static str {
        "FirstPlugin"
    }

    async fn shutdown_hook(&mut self) -> anyhow::Result<()> {
        record("first.shutdown");
        Ok(())
    }
}

struct FailingAssemblePlugin;

#[async_trait]
impl Plugin for FailingAssemblePlugin {
    fn name(&self) -> &'static str {
        "FailingAssemblePlugin"
    }

    fn dependencies(&self) -> &[&'static str] {
        &["FirstPlugin"]
    }

    async fn assemble(&mut self, _extensions: &mut Extensions) -> anyhow::Result<()> {
        Err(anyhow::anyhow!("intentional assemble failure"))
    }

    async fn shutdown_hook(&mut self) -> anyhow::Result<()> {
        record("failing.shutdown");
        Ok(())
    }
}

struct TrailingPlugin;

#[async_trait]
impl Plugin for TrailingPlugin {
    fn name(&self) -> &'static str {
        "TrailingPlugin"
    }

    fn dependencies(&self) -> &[&'static str] {
        &["FailingAssemblePlugin"]
    }

    async fn shutdown_hook(&mut self) -> anyhow::Result<()> {
        record("trailing.shutdown");
        Ok(())
    }
}

#[test]
fn runs_shutdown_hooks_only_for_plugins_assembled_before_failure() {
    Application::new()
        .register_plugin(FirstPlugin)
        .register_plugin(FailingAssemblePlugin)
        .register_plugin(TrailingPlugin)
        .set_main_loop_hook(drop)
        .run();

    assert_eq!(
        *EVENTS.lock().unwrap(),
        vec!["first.shutdown"],
        "assemble 失败时仅先前完成装配的插件应触发 shutdown_hook"
    );
}
