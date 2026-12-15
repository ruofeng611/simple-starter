//! 强类型切面：advice 能拿到参数元组与返回结果，并能修改后继续执行。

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
pub trait Greeter: Injectable {
    async fn greet(&self, name: String, times: u64) -> anyhow::Result<String>;
    async fn raw(&self) -> anyhow::Result<String>;
}

#[component]
pub struct GreeterImpl;

#[aspect]
#[async_trait]
impl Greeter for GreeterImpl {
    #[advise(AuditAspect)]
    async fn greet(&self, name: String, times: u64) -> anyhow::Result<String> {
        record(format!("method:{name}:{times}"));
        Ok(format!("{name}x{times}"))
    }

    async fn raw(&self) -> anyhow::Result<String> {
        record("raw");
        Ok("raw".to_string())
    }
}

#[component(name = "auditCustom")]
pub struct AuditAspect;

#[async_trait]
impl Around for AuditAspect {
    async fn around<A, R, F, Fut>(
        &self,
        ctx: &MethodContext<'_>,
        mut args: A,
        next: F,
    ) -> anyhow::Result<R>
    where
        A: Debug + Clone + Send + Sync + Any,
        R: Debug + Send + Any,
        F: FnOnce(A) -> Fut + Send,
        Fut: Future<Output = anyhow::Result<R>> + Send,
    {
        record(format!("advice:{}::{}", ctx.component, ctx.method));

        if let Some((name, times)) = (&mut args as &mut dyn Any).downcast_mut::<(String, u64)>() {
            record(format!("args:{name}:{times}"));
            *times += 1;
        }

        let result = next(args).await;
        match result {
            Ok(mut value) => {
                if let Some(text) = (&mut value as &mut dyn Any).downcast_mut::<String>() {
                    text.push('!');
                    record("result-modified");
                }
                Ok(value)
            }
            Err(error) => Err(error),
        }
    }
}

#[component(init_method = "init")]
pub struct GreeterConsumer {
    #[inject]
    greeter: Arc<dyn Greeter>,
}

impl GreeterConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        let greeting = self.greeter.greet("qoder".to_string(), 2).await?;
        record(format!("consumer:{greeting}"));
        let raw = self.greeter.raw().await?;
        record(format!("consumer-raw:{raw}"));
        Ok(())
    }
}

#[test]
fn advice_sees_and_modifies_arguments_and_results() {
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
            "advice:GreeterImpl::greet",
            "args:qoder:2",
            "method:qoder:3",
            "result-modified",
            "consumer:qoderx3!",
            "raw",
            "consumer-raw:raw",
        ],
        "advice 未正确读取/修改参数与返回值，或未标记方法被意外拦截"
    );
}
