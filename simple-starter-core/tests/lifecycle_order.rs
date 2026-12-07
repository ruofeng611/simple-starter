//! 生命周期顺序：bean 级 init 依赖序、容器级批次时机、destroy 逆序。

use simple_starter_core::{
    Application, ComponentContainer, ComponentLifecycle, anyhow, component, lifecycle,
};
use std::sync::{Arc, Mutex};

static EVENTS: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn record(event: &'static str) {
    EVENTS.lock().unwrap().push(event);
}

#[component(init_method = "init", destroy_method = "destroy")]
struct First;

impl First {
    async fn init(&self) -> anyhow::Result<()> {
        record("first.init");
        Ok(())
    }

    async fn destroy(self) -> anyhow::Result<()> {
        record("first.destroy");
        Ok(())
    }
}

#[lifecycle]
#[async_trait::async_trait]
impl ComponentLifecycle for First {
    async fn after_all_ready(&self, _container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
        record("first.after_all_ready");
        Ok(())
    }

    async fn before_destroy(&self, _container: &Arc<ComponentContainer>) -> anyhow::Result<()> {
        record("first.before_destroy");
        Ok(())
    }
}

#[component(init_method = "init", destroy_method = "destroy")]
struct Second {
    #[inject]
    _first: Arc<First>,
}

impl Second {
    async fn init(&self) -> anyhow::Result<()> {
        record("second.init");
        Ok(())
    }

    async fn destroy(self) -> anyhow::Result<()> {
        record("second.destroy");
        Ok(())
    }
}

#[test]
fn runs_lifecycle_in_expected_order() {
    Application::new().set_main_loop_hook(drop).run();

    let events = EVENTS.lock().unwrap().clone();
    let pos = |event: &str| {
        events
            .iter()
            .position(|e| *e == event)
            .unwrap_or_else(|| panic!("缺少事件 {event}: {events:?}"))
    };

    assert!(
        pos("first.init") < pos("second.init"),
        "依赖应先于依赖者初始化: {events:?}"
    );
    assert!(
        pos("second.init") < pos("first.after_all_ready"),
        "after_all_ready 应在全部 init 之后: {events:?}"
    );
    assert!(
        pos("first.after_all_ready") < pos("first.before_destroy"),
        "before_destroy 应在 after_all_ready 之后: {events:?}"
    );
    assert!(
        pos("first.before_destroy") < pos("second.destroy"),
        "before_destroy 应在销毁循环之前: {events:?}"
    );
    assert!(
        pos("second.destroy") < pos("first.destroy"),
        "销毁应按创建顺序逆序: {events:?}"
    );
}
