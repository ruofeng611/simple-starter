//! 条件注册 `on_missing_trait` 默认实现被用户实现覆盖时，
//! 依赖 `Arc<dyn Trait>` 的消费方仍应正常建图并注入用户实现。

use simple_starter_core::{
    Application, ComponentCondition, Injectable, anyhow, component, injectable,
};
use std::sync::{Arc, Mutex};

static RESOLVED: Mutex<Option<&'static str>> = Mutex::new(None);

trait Greeter: Injectable {
    fn greet(&self) -> &'static str;
}

#[component(
    name = "defaultGreeter",
    condition = ComponentCondition::on_missing_trait::<dyn Greeter>()
)]
struct DefaultGreeter;

#[injectable]
impl Greeter for DefaultGreeter {
    fn greet(&self) -> &'static str {
        "default"
    }
}

#[component]
struct CustomGreeter;

#[injectable]
impl Greeter for CustomGreeter {
    fn greet(&self) -> &'static str {
        "custom"
    }
}

#[component(init_method = "init")]
struct GreeterConsumer {
    #[inject]
    greeter: Arc<dyn Greeter>,
}

impl GreeterConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        *RESOLVED.lock().unwrap() = Some(self.greeter.greet());
        Ok(())
    }
}

#[test]
fn overrides_default_trait_impl_without_breaking_graph_building() {
    Application::new().set_main_loop_hook(drop).run();

    assert_eq!(
        *RESOLVED.lock().unwrap(),
        Some("custom"),
        "默认实现被条件过滤移除后，消费方应成功建图并注入自定义实现"
    );
}
