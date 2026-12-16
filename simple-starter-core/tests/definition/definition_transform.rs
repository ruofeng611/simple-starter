//! 定义变换：装配期按配置新增组件、同名替换、批量移除。
//!
//! 转换器在 `assemble` 阶段注册到核心预置的 `DefinitionTransformerRegistry`，加载期应用后：
//! 1. 新增：`generated.worker` 按配置生成，并被 `DynamicConsumer` 按名称注入；
//! 2. 同名替换：`Replaceable` 移除后以同名重新加入，原定义不再参与创建；
//! 3. 移除：`RemovedMarker` 的 init 不会执行。

use std::sync::{Arc, Mutex};

use simple_starter_core::toml::Value;
use simple_starter_core::{
    Application, ComponentDefinition, ComponentWrapper, DefinitionSet, DefinitionTransformer,
    DefinitionTransformerRegistry, Extensions, Plugin, anyhow, component,
};

static EVENTS: Mutex<Vec<String>> = Mutex::new(Vec::new());

fn record(event: impl Into<String>) {
    EVENTS.lock().unwrap().push(event.into());
}

struct Worker {
    label: String,
}

#[component(init_method = "init")]
struct RemovedMarker;

impl RemovedMarker {
    async fn init(&self) -> anyhow::Result<()> {
        record("removed-marker-init");
        Ok(())
    }
}

#[component]
struct Replaceable;

#[component(init_method = "init")]
struct DynamicConsumer {
    #[inject(name = "generated.worker")]
    worker: Arc<Worker>,
    #[inject(name = "Replaceable")]
    _replaceable: Arc<Replaceable>,
}

impl DynamicConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        record(format!("consumer({})", self.worker.label));
        Ok(())
    }
}

struct TransformTestPlugin;

#[async_trait::async_trait]
impl Plugin for TransformTestPlugin {
    fn name(&self) -> &'static str {
        "definition-transform-test"
    }

    async fn assemble(&mut self, extensions: &mut Extensions) -> anyhow::Result<()> {
        extensions
            .get_mut::<DefinitionTransformerRegistry>()
            .expect("core pre-installs DefinitionTransformerRegistry before assemble")
            .register(Box::new(TransformTestTransformer))?;
        Ok(())
    }
}

struct TransformTestTransformer;

impl DefinitionTransformer for TransformTestTransformer {
    fn name(&self) -> &'static str {
        "definition-transform-test"
    }

    fn apply(&self, definitions: &mut DefinitionSet, config: &Value) -> anyhow::Result<()> {
        anyhow::ensure!(
            definitions.remove("RemovedMarker").is_some(),
            "expected inventory component 'RemovedMarker'"
        );

        anyhow::ensure!(
            definitions.remove("Replaceable").is_some(),
            "expected inventory component 'Replaceable'"
        );
        definitions.add(ComponentDefinition::new::<Replaceable>(
            "Replaceable",
            Arc::new(|| {
                Box::new(ComponentWrapper::<Replaceable>::new(
                    Box::new(|_container, _config| {
                        Box::pin(async move {
                            record("replacement-created");
                            Ok(Replaceable)
                        })
                    }),
                    None,
                    None,
                ))
            }),
        ));

        let label = config
            .get("gen")
            .and_then(|section| section.get("label"))
            .and_then(Value::as_str)
            .unwrap_or("default")
            .to_string();
        definitions.add(ComponentDefinition::new::<Worker>(
            "generated.worker",
            Arc::new(move || {
                let label = label.clone();
                Box::new(ComponentWrapper::<Worker>::new(
                    Box::new(move |_container, _config| {
                        let label = label.clone();
                        Box::pin(async move {
                            record(format!("worker-created({})", label));
                            Ok(Worker { label })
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
fn transformer_adds_replaces_and_removes_definitions() {
    let config: Value =
        simple_starter_core::toml::from_str("[gen]\nlabel = \"from-config\"\n").unwrap();

    Application::new()
        .register_plugin(TransformTestPlugin)
        .add_default_config(config)
        .set_main_loop_hook(drop)
        .run();

    let events = EVENTS.lock().unwrap().clone();
    let position = |tag: &str| events.iter().position(|event| event == tag);

    assert!(
        position("worker-created(from-config)").is_some(),
        "新增定义的 create 未执行（配置未传入转换器？）: {events:?}"
    );
    assert!(
        position("replacement-created").is_some(),
        "同名替换定义的 create 未执行: {events:?}"
    );
    assert!(
        position("consumer(from-config)").is_some(),
        "动态组件未被按名称注入: {events:?}"
    );
    assert!(
        position("worker-created(from-config)") < position("consumer(from-config)"),
        "依赖应先于消费者创建: {events:?}"
    );
    assert!(
        position("removed-marker-init").is_none(),
        "被移除的定义不应参与创建: {events:?}"
    );
}
