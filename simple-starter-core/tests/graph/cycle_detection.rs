//! 循环依赖检测：环在创建任何组件之前一次性检出，启动流程中止。
//!
//! `run()` 对启动失败只记日志并返回（不 panic），因此以两个可观测副作用断言：
//! 1. 任一组件的 init 均未执行（环在创建阶段之前检出）；
//! 2. 主循环钩子未被调用（启动在进入主循环之前中止）。

use simple_starter_core::{Application, anyhow, component};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

static INIT_RAN: AtomicBool = AtomicBool::new(false);
static MAIN_LOOP_RAN: AtomicBool = AtomicBool::new(false);

#[component(init_method = "init")]
struct CycleA {
    #[inject]
    _b: Arc<CycleB>,
}

impl CycleA {
    async fn init(&self) -> anyhow::Result<()> {
        INIT_RAN.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[component(init_method = "init")]
struct CycleB {
    #[inject]
    _a: Arc<CycleA>,
}

impl CycleB {
    async fn init(&self) -> anyhow::Result<()> {
        INIT_RAN.store(true, Ordering::SeqCst);
        Ok(())
    }
}

#[test]
fn rejects_cyclic_dependencies_before_creating_components() {
    Application::new()
        .set_main_loop_hook(|app| {
            MAIN_LOOP_RAN.store(true, Ordering::SeqCst);
            drop(app);
        })
        .run();

    assert!(
        !INIT_RAN.load(Ordering::SeqCst),
        "存在环时不应创建或初始化任何组件"
    );
    assert!(
        !MAIN_LOOP_RAN.load(Ordering::SeqCst),
        "存在环时启动应在进入主循环之前中止"
    );
}
