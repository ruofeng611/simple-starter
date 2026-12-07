//! 组件拓扑排序：依赖必须先于依赖者创建并初始化（Kahn 排序）。

use simple_starter_core::{Application, anyhow, component};
use std::sync::{Arc, Mutex};

static INIT_ORDER: Mutex<Vec<&'static str>> = Mutex::new(Vec::new());

fn record(name: &'static str) {
    INIT_ORDER.lock().unwrap().push(name);
}

#[component(init_method = "init")]
struct A;

impl A {
    async fn init(&self) -> anyhow::Result<()> {
        record("A");
        Ok(())
    }
}

#[component(init_method = "init")]
struct B {
    #[inject]
    _a: Arc<A>,
}

impl B {
    async fn init(&self) -> anyhow::Result<()> {
        record("B");
        Ok(())
    }
}

#[component(init_method = "init")]
struct C {
    #[inject]
    _a: Arc<A>,
}

impl C {
    async fn init(&self) -> anyhow::Result<()> {
        record("C");
        Ok(())
    }
}

#[component(init_method = "init")]
struct D {
    #[inject]
    _b: Arc<B>,
    #[inject]
    _c: Arc<C>,
}

impl D {
    async fn init(&self) -> anyhow::Result<()> {
        record("D");
        Ok(())
    }
}

#[test]
fn initializes_in_dependency_order() {
    Application::new().set_main_loop_hook(drop).run();

    let order = INIT_ORDER.lock().unwrap().clone();
    assert_eq!(order.len(), 4, "所有组件都应完成 init，实际: {order:?}");

    let pos = |name: &str| {
        order
            .iter()
            .position(|n| *n == name)
            .unwrap_or_else(|| panic!("缺少组件 {name} 的 init 记录: {order:?}"))
    };

    assert!(pos("A") < pos("B"), "A 应先于 B 初始化: {order:?}");
    assert!(pos("A") < pos("C"), "A 应先于 C 初始化: {order:?}");
    assert!(pos("B") < pos("D"), "B 应先于 D 初始化: {order:?}");
    assert!(pos("C") < pos("D"), "C 应先于 D 初始化: {order:?}");
}
