//! `#[aspect]` 按类型包装全部实例：同一具体类型经两个 provider 注册为不同名称时，
//! 两个实例都应加上切面，且 advice 看到各自的实例名。

use std::any::Any;
use std::fmt::Debug;
use std::future::Future;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use simple_starter_aop::{Around, MethodContext, aspect};
use simple_starter_core::{Application, Injectable, anyhow, component, provider};

static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(event: impl Into<String>) {
    EVENTS
        .lock()
        .expect("event log poisoned")
        .push(event.into());
}

pub struct MultiImpl;

#[provider(name = "multi.a")]
async fn make_a() -> anyhow::Result<MultiImpl> {
    Ok(MultiImpl)
}

#[provider(name = "multi.b")]
async fn make_b() -> anyhow::Result<MultiImpl> {
    Ok(MultiImpl)
}

#[async_trait]
pub trait MultiService: Injectable {
    async fn ping(&self) -> anyhow::Result<()>;
}

#[aspect]
#[async_trait]
impl MultiService for MultiImpl {
    #[advise(MultiAspect)]
    async fn ping(&self) -> anyhow::Result<()> {
        record("method:ping");
        Ok(())
    }
}

#[component]
pub struct MultiAspect;

#[async_trait]
impl Around for MultiAspect {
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
pub struct MultiConsumer {
    #[inject(name = "multi.a")]
    a: Arc<dyn MultiService>,
    #[inject(name = "multi.b")]
    b: Arc<dyn MultiService>,
}

impl MultiConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        self.a.ping().await?;
        self.b.ping().await?;
        Ok(())
    }
}

#[test]
fn aspect_wraps_every_instance_of_the_declared_type() {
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
            "advice:multi.a::ping",
            "method:ping",
            "advice:multi.b::ping",
            "method:ping",
        ],
        "同类型的第二个实例未被代理，或实例名未传入通知"
    );
}
