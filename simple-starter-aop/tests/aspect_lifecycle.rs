//! 被代理组件仍按声明类型执行生命周期回调与 init/destroy。

use std::any::Any;
use std::fmt::Debug;
use std::future::Future;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use simple_starter_aop::{Around, MethodContext, aspect};
use simple_starter_core::{
    Application, ComponentContainer, ComponentLifecycle, Injectable, anyhow, component, lifecycle,
};

static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(event: impl Into<String>) {
    EVENTS
        .lock()
        .expect("event log poisoned")
        .push(event.into());
}

#[async_trait]
pub trait LifecycleApi: Injectable {
    async fn ping(&self) -> anyhow::Result<()>;
}

#[component(init_method = "init", destroy_method = "destroy")]
pub struct LifecycleImpl;

impl LifecycleImpl {
    async fn init(&self) -> anyhow::Result<()> {
        record("init");
        Ok(())
    }

    async fn destroy(self) -> anyhow::Result<()> {
        record("destroy");
        Ok(())
    }
}

#[lifecycle]
#[async_trait]
impl ComponentLifecycle for LifecycleImpl {
    async fn after_all_ready(&self, _container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
        record("after_all_ready");
        Ok(())
    }

    async fn before_destroy(&self, _container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
        record("before_destroy");
        Ok(())
    }
}

#[aspect]
#[async_trait]
impl LifecycleApi for LifecycleImpl {
    #[advise(LifecycleAspect)]
    async fn ping(&self) -> anyhow::Result<()> {
        record("method");
        Ok(())
    }
}

#[component]
pub struct LifecycleAspect;

#[async_trait]
impl Around for LifecycleAspect {
    async fn around<A, R, F, Fut>(
        &self,
        _ctx: &MethodContext<'_>,
        args: A,
        next: F,
    ) -> anyhow::Result<R>
    where
        A: Debug + Clone + Send + Sync + Any,
        R: Debug + Send + Any,
        F: FnOnce(A) -> Fut + Send,
        Fut: Future<Output = anyhow::Result<R>> + Send,
    {
        record("advice-before");
        let result = next(args).await;
        record("advice-after");
        result
    }
}

#[component(init_method = "init")]
pub struct LifecycleConsumer {
    #[inject]
    api: Arc<dyn LifecycleApi>,
}

impl LifecycleConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        self.api.ping().await
    }
}

#[test]
fn proxied_component_keeps_init_destroy_and_lifecycle_batches() {
    Application::new()
        .register_plugin(simple_starter_aop::AopPlugin::new())
        .set_main_loop_hook(|app| {
            drop(app);
        })
        .run();

    let events = EVENTS.lock().expect("event log poisoned").clone();
    assert_eq!(
        events,
        vec![
            "init",
            "advice-before",
            "method",
            "advice-after",
            "after_all_ready",
            "before_destroy",
            "destroy",
        ],
        "代理后生命周期或 init/destroy 转发不符合预期"
    );
}
