//! 被 `#[aspect]` 代理的组件同时作为 `#[event_listener]` 时，
//! 事件收集应按声明类型还原原实例并成功派发事件，同时切面拦截继续生效。

use async_trait::async_trait;
use simple_starter_aop::{AopPlugin, MethodContext, SimpleAspect, aspect};
use simple_starter_core::{
    Application, EventListener, EventPublisher, EventPublisherExt, Injectable, anyhow, component,
    event_listener,
};
use std::sync::{Arc, Mutex};

static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(event: impl Into<String>) {
    EVENTS.lock().unwrap().push(event.into());
}

#[derive(Clone)]
struct PingEvent {
    payload: &'static str,
}

#[async_trait]
pub trait WorkerApi: Injectable {
    async fn work(&self) -> anyhow::Result<()>;
}

#[component]
pub struct TraceAspect;

#[async_trait]
impl SimpleAspect for TraceAspect {
    async fn before(&self, ctx: &MethodContext<'_>) -> anyhow::Result<()> {
        record(format!("before:{}::{}", ctx.component, ctx.method));
        Ok(())
    }
}

#[component]
pub struct ProxiedListener;

#[aspect(mode = "simple", advice = [TraceAspect])]
#[async_trait]
impl WorkerApi for ProxiedListener {
    async fn work(&self) -> anyhow::Result<()> {
        record("work");
        Ok(())
    }
}

#[event_listener]
#[async_trait]
impl EventListener<PingEvent> for ProxiedListener {
    async fn on_event(&self, event: &PingEvent) -> anyhow::Result<()> {
        record(format!("event:{}", event.payload));
        Ok(())
    }
}

#[component]
pub struct Caller {
    #[inject]
    worker: Arc<dyn WorkerApi>,
    #[inject]
    publisher: Arc<dyn EventPublisher>,
}

#[test]
fn proxied_component_still_receives_published_events() {
    Application::new()
        .register_plugin(AopPlugin::new())
        .add_startup_hook(|ctx| {
            let caller = ctx.container().get_component::<Caller>().unwrap();
            async move {
                caller.worker.work().await?;
                caller
                    .publisher
                    .publish_event(&PingEvent { payload: "ok" })
                    .await?;
                Ok(())
            }
        })
        .set_main_loop_hook(drop)
        .run();

    let events = EVENTS.lock().unwrap().clone();
    assert_eq!(
        events,
        vec![
            "before:ProxiedListener::work".to_string(),
            "work".to_string(),
            "event:ok".to_string(),
        ]
    );
}
