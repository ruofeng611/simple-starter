//! `#[aspect]` 按声明类型匹配自定义组件名，名字注入拿到代理。

use std::any::Any;
use std::fmt::Debug;
use std::future::Future;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use simple_starter_aop::{Around, MethodContext, aspect};
use simple_starter_core::{Application, Injectable, anyhow, component};

static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(event: impl Into<String>) {
    EVENTS
        .lock()
        .expect("event log poisoned")
        .push(event.into());
}

#[async_trait]
pub trait CustomGreeter: Injectable {
    async fn hello(&self) -> anyhow::Result<String>;
}

#[component(name = "customGreeter")]
pub struct CustomGreeterImpl;

#[aspect]
#[async_trait]
impl CustomGreeter for CustomGreeterImpl {
    #[advise(CustomAspect)]
    async fn hello(&self) -> anyhow::Result<String> {
        record("method:hello");
        Ok("hello".to_string())
    }
}

#[component]
pub struct CustomAspect;

#[async_trait]
impl Around for CustomAspect {
    async fn around<A, R, F, Fut>(
        &self,
        ctx: &MethodContext<'_>,
        args: A,
        next: F,
    ) -> anyhow::Result<R>
    where
        A: Debug + Clone + Send + Sync + Any,
        R: Debug + Send + Any,
        F: FnOnce(A) -> Fut + Send,
        Fut: Future<Output = anyhow::Result<R>> + Send,
    {
        record(format!("advice:{}::{}", ctx.component, ctx.method));
        next(args).await
    }
}

#[component(init_method = "init")]
pub struct CustomNameConsumer {
    #[inject(name = "customGreeter")]
    greeter: Arc<dyn CustomGreeter>,
}

impl CustomNameConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        record(format!("consumer:{}", self.greeter.hello().await?));
        Ok(())
    }
}

#[test]
fn aspect_matches_custom_named_component_by_declared_type() {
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
            "advice:customGreeter::hello",
            "method:hello",
            "consumer:hello",
        ],
        "自定义组件名未被按类型命中，或名字注入未拿到代理"
    );
}
