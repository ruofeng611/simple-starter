//! 定义变换：转换器加入与 inventory 组件同名的定义时，安装期重名校验失败，
//! 启动在创建任何组件之前中止。
//!
//! `run()` 对启动失败只记日志并返回（不 panic），因此以可观测副作用断言：
//! 1. 主循环钩子未被调用；
//! 2. 组件 create 从未执行。

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

use simple_starter_core::toml::Value;
use simple_starter_core::{
    Application, ComponentDefinition, ComponentWrapper, DefinitionSet, DefinitionTransformer,
    DefinitionTransformerRegistry, Extensions, Plugin, anyhow, component,
};

static MAIN_LOOP_RAN: AtomicBool = AtomicBool::new(false);
static CREATED: AtomicBool = AtomicBool::new(false);

#[component]
struct Existing;

struct DuplicateWorker;

struct DuplicatePlugin;

#[async_trait::async_trait]
impl Plugin for DuplicatePlugin {
    fn name(&self) -> &'static str {
        "definition-transform-duplicate"
    }

    async fn assemble(&mut self, extensions: &mut Extensions) -> anyhow::Result<()> {
        extensions
            .get_mut::<DefinitionTransformerRegistry>()
            .expect("core pre-installs DefinitionTransformerRegistry before assemble")
            .register(Box::new(DuplicateTransformer))?;
        Ok(())
    }
}

struct DuplicateTransformer;

impl DefinitionTransformer for DuplicateTransformer {
    fn name(&self) -> &'static str {
        "definition-transform-duplicate"
    }

    fn apply(&self, definitions: &mut DefinitionSet, _config: &Value) -> anyhow::Result<()> {
        definitions.add(ComponentDefinition::new::<DuplicateWorker>(
            "Existing",
            Arc::new(|| {
                Box::new(ComponentWrapper::<DuplicateWorker>::new(
                    Box::new(|_container, _config| {
                        Box::pin(async move {
                            CREATED.store(true, Ordering::SeqCst);
                            Ok(DuplicateWorker)
                        })
                    }),
                    None,
                    None,
                ))
            }),
        ));
        Ok(())
    }
}

#[test]
fn duplicate_generated_name_aborts_startup() {
    Application::new()
        .register_plugin(DuplicatePlugin)
        .set_main_loop_hook(|app| {
            MAIN_LOOP_RAN.store(true, Ordering::SeqCst);
            drop(app);
        })
        .run();

    assert!(
        !MAIN_LOOP_RAN.load(Ordering::SeqCst),
        "重名应在安装期中止启动，不应进入主循环"
    );
    assert!(
        !CREATED.load(Ordering::SeqCst),
        "启动中止时不应创建任何组件"
    );
}
