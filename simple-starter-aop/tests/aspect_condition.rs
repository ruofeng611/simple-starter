//! 条件过滤双类型快照：被代理组件的声明类型仍应被 `on_missing_type::<T>()` 视为存在。

use std::any::Any;
use std::fmt::Debug;
use std::future::Future;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use simple_starter_aop::{Around, MethodContext, aspect};
use simple_starter_core::{
    Application, ComponentCondition, Injectable, anyhow, component, provider,
};

static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(event: impl Into<String>) {
    EVENTS
        .lock()
        .expect("event log poisoned")
        .push(event.into());
}

#[async_trait]
pub trait ExtensionApi: Injectable {
    async fn ping(&self) -> anyhow::Result<()>;
}

#[component]
pub struct ExtensionImpl;

#[aspect]
#[async_trait]
impl ExtensionApi for ExtensionImpl {
    #[advise(SilentAspect)]
    async fn ping(&self) -> anyhow::Result<()> {
        record("proxy-called");
        Ok(())
    }
}

#[component]
pub struct SilentAspect;

#[async_trait]
impl Around for SilentAspect {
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
        next(args).await
    }
}

pub struct FallbackMarker;

#[provider(name = "extension.fallback", condition = ComponentCondition::on_missing_type::<ExtensionImpl>())]
async fn fallback_extension() -> anyhow::Result<FallbackMarker> {
    record("fallback-created");
    Ok(FallbackMarker)
}

#[component(init_method = "init")]
pub struct ConditionConsumer {
    #[inject]
    api: Arc<dyn ExtensionApi>,
}

impl ConditionConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        self.api.ping().await
    }
}

#[test]
fn on_missing_type_sees_the_declared_type_of_a_proxied_component() {
    Application::new()
        .register_plugin(simple_starter_aop::AopPlugin::new())
        .set_main_loop_hook(|app| {
            drop(app);
        })
        .run();

    let events = EVENTS.lock().expect("event log poisoned").clone();
    assert_eq!(
        events,
        vec!["proxy-called"],
        "on_missing_type 未识别被代理组件的声明类型，误注册了默认实现"
    );
}
