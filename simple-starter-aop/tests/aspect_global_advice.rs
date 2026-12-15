//! 全局切面与方法级切面：`#[aspect(advice = [...])]` 应用于全部方法，
//! 方法上的 `#[advise(...)]` 只追加到目标方法；同类型 advice 去重。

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
pub trait GlobalApi: Injectable {
    async fn greet(&self, name: String) -> anyhow::Result<String>;
    async fn ping(&self) -> anyhow::Result<()>;
    async fn echo(&self) -> anyhow::Result<String>;
}

#[component]
pub struct GlobalImpl;

#[aspect(advice = [GlobalAspect])]
#[async_trait]
impl GlobalApi for GlobalImpl {
    #[advise(LocalAspect)]
    async fn greet(&self, name: String) -> anyhow::Result<String> {
        record("method:greet");
        Ok(format!("hi {name}"))
    }

    async fn ping(&self) -> anyhow::Result<()> {
        record("method:ping");
        Ok(())
    }

    #[advise(GlobalAspect)]
    async fn echo(&self) -> anyhow::Result<String> {
        record("method:echo");
        Ok("echo".to_string())
    }
}

#[component]
pub struct GlobalAspect;

#[component]
pub struct LocalAspect;

async fn record_around<A, R, F, Fut>(
    label: &str,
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
    record(format!("{label}-before:{}", ctx.method));
    let result = next(args).await;
    record(format!("{label}-after:{}", ctx.method));
    result
}

#[async_trait]
impl Around for GlobalAspect {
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
        record_around("global", ctx, args, next).await
    }
}

#[async_trait]
impl Around for LocalAspect {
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
        record_around("local", ctx, args, next).await
    }
}

#[component(init_method = "init")]
pub struct GlobalConsumer {
    #[inject]
    api: Arc<dyn GlobalApi>,
}

impl GlobalConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        let text = self.api.greet("qoder".to_string()).await?;
        record(format!("result:greet:{text}"));
        self.api.ping().await?;
        let echo = self.api.echo().await?;
        record(format!("result:echo:{echo}"));
        Ok(())
    }
}

#[test]
fn global_advice_covers_all_methods_and_local_advice_is_additive() {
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
            "global-before:greet",
            "local-before:greet",
            "method:greet",
            "local-after:greet",
            "global-after:greet",
            "result:greet:hi qoder",
            "global-before:ping",
            "method:ping",
            "global-after:ping",
            "global-before:echo",
            "method:echo",
            "global-after:echo",
            "result:echo:echo",
        ],
        "全局切面顺序、方法级追加或同类型去重不符合预期"
    );
}
