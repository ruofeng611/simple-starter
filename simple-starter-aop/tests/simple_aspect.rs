//! 轻量切面：before/after 不读取成功参数与返回值，after 可拿到失败错误。
//!
//! 参数类型 `NonCloneArg` 与返回类型 `NonDebugResult` 均未派生 Clone/Debug，
//! 证明轻量切面不需要参数与返回值的额外类型约束。

use std::fmt;
use std::sync::{Arc, Mutex};

use async_trait::async_trait;
use simple_starter_aop::{AopPlugin, MethodContext, SimpleAspect, aspect};
use simple_starter_core::{Application, Injectable, anyhow, component};

static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(event: impl Into<String>) {
    EVENTS
        .lock()
        .expect("event log poisoned")
        .push(event.into());
}

pub struct NonCloneArg(String);

pub struct NonDebugResult(String);

#[derive(Debug)]
struct BusinessError;

impl fmt::Display for BusinessError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str("business-failed")
    }
}

impl std::error::Error for BusinessError {}

#[async_trait]
pub trait SimpleApi: Injectable {
    async fn process(&self, arg: NonCloneArg, count: u8) -> anyhow::Result<NonDebugResult>;
    async fn fail_method(&self) -> anyhow::Result<()>;
    async fn reject(&self) -> anyhow::Result<()>;
    async fn local_reject(&self) -> anyhow::Result<()>;
    async fn after_fail(&self) -> anyhow::Result<()>;
}

#[component]
pub struct SimpleImpl;

#[aspect(mode = "simple", advice = [GlobalSimpleAspect])]
#[async_trait]
impl SimpleApi for SimpleImpl {
    #[advise(LocalSimpleAspect)]
    async fn process(&self, arg: NonCloneArg, count: u8) -> anyhow::Result<NonDebugResult> {
        record(format!("method:process:{}:{count}", arg.0));
        Ok(NonDebugResult(format!("{}-{count}", arg.0)))
    }

    async fn fail_method(&self) -> anyhow::Result<()> {
        record("method:fail_method");
        Err(BusinessError.into())
    }

    async fn reject(&self) -> anyhow::Result<()> {
        record("method:reject");
        Ok(())
    }

    #[advise(LocalSimpleAspect)]
    async fn local_reject(&self) -> anyhow::Result<()> {
        record("method:local_reject");
        Ok(())
    }

    async fn after_fail(&self) -> anyhow::Result<()> {
        record("method:after_fail");
        Ok(())
    }
}

#[component]
pub struct GlobalSimpleAspect;

#[component]
pub struct LocalSimpleAspect;

#[async_trait]
impl SimpleAspect for GlobalSimpleAspect {
    async fn before(&self, ctx: &MethodContext<'_>) -> anyhow::Result<()> {
        record(format!("global-before:{}", ctx.method));
        if ctx.method == "reject" {
            return Err(anyhow::anyhow!("rejected"));
        }
        Ok(())
    }

    async fn after(
        &self,
        ctx: &MethodContext<'_>,
        error: Option<&anyhow::Error>,
    ) -> anyhow::Result<()> {
        let ok = error.is_none();
        record(format!("global-after:{}:{ok}", ctx.method));
        if let Some(error) = error {
            let typed = error.downcast_ref::<BusinessError>().is_some();
            record(format!("global-error:{}:{error}:typed={typed}", ctx.method));
        }
        if ctx.method == "after_fail" && ok {
            return Err(anyhow::anyhow!("after-failed"));
        }
        Ok(())
    }
}

#[async_trait]
impl SimpleAspect for LocalSimpleAspect {
    async fn before(&self, ctx: &MethodContext<'_>) -> anyhow::Result<()> {
        record(format!("local-before:{}", ctx.method));
        if ctx.method == "local_reject" {
            return Err(anyhow::anyhow!("local-rejected"));
        }
        Ok(())
    }

    async fn after(
        &self,
        ctx: &MethodContext<'_>,
        error: Option<&anyhow::Error>,
    ) -> anyhow::Result<()> {
        record(format!("local-after:{}:{}", ctx.method, error.is_none()));
        Ok(())
    }
}

#[component(init_method = "init")]
pub struct SimpleConsumer {
    #[inject]
    api: Arc<dyn SimpleApi>,
}

impl SimpleConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        let result = self.api.process(NonCloneArg("x".to_string()), 3).await?;
        record(format!("result:process:{}", result.0));

        let error = self
            .api
            .fail_method()
            .await
            .expect_err("expected business error");
        record(format!("result:fail_method:{error}"));

        let error = self.api.reject().await.expect_err("expected rejection");
        record(format!("result:reject:{error}"));

        let error = self
            .api
            .local_reject()
            .await
            .expect_err("expected local rejection");
        record(format!("result:local_reject:{error}"));

        let error = self
            .api
            .after_fail()
            .await
            .expect_err("expected after error");
        record(format!("result:after_fail:{error}"));
        Ok(())
    }
}

#[test]
fn simple_aspect_does_not_require_argument_or_result_bounds() {
    Application::new()
        .register_plugin(AopPlugin::new())
        .set_main_loop_hook(|app| {
            drop(app);
        })
        .run();

    let events = EVENTS.lock().expect("event log poisoned").clone();
    assert_eq!(
        events,
        vec![
            "global-before:process",
            "local-before:process",
            "method:process:x:3",
            "local-after:process:true",
            "global-after:process:true",
            "result:process:x-3",
            "global-before:fail_method",
            "method:fail_method",
            "global-after:fail_method:false",
            "global-error:fail_method:business-failed:typed=true",
            "result:fail_method:business-failed",
            "global-before:reject",
            "result:reject:rejected",
            "global-before:local_reject",
            "local-before:local_reject",
            "global-after:local_reject:false",
            "global-error:local_reject:local-rejected:typed=false",
            "result:local_reject:local-rejected",
            "global-before:after_fail",
            "method:after_fail",
            "global-after:after_fail:true",
            "result:after_fail:after-failed",
        ],
        "轻量切面的顺序、错误信息传递、错误策略或无约束路径不符合预期"
    );
}
