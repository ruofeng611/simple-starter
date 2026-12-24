//! `#[value]` 绑定：组件字段与 provider 参数直接读取合并配置中的具体值。

use simple_starter_core::toml::Value;
use simple_starter_core::{Application, anyhow, component, provider};
use std::sync::{Arc, Mutex};

static OBSERVED: Mutex<Option<String>> = Mutex::new(None);

fn record(value: String) {
    *OBSERVED.lock().unwrap() = Some(value);
}

#[component]
struct Dependency;

struct BackedService {
    name: String,
    port: u16,
}

#[provider]
fn backed_service(
    #[value("service.name")] name: String,
    #[value(path = "service.port")] port: u16,
    #[inject] _dep: Arc<Dependency>,
) -> BackedService {
    BackedService { name, port }
}

#[component(init_method = "init")]
struct ValueConsumer {
    #[value("service.name")]
    name: String,
    #[value("service.port")]
    port: u16,
    #[value("service.enabled")]
    enabled: bool,
    #[value("service.tags")]
    tags: Vec<String>,
    #[value("service.nested.ratio")]
    ratio: f64,
    #[inject]
    backed: Arc<BackedService>,
    defaulted: Option<String>,
}

impl ValueConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        let tags = self.tags.join(",");
        let defaulted = self.defaulted.as_deref().unwrap_or("none");
        record(format!(
            "{}|{}|{}|{}|{:.2}|{}|{}|{}",
            self.name,
            self.port,
            self.enabled,
            tags,
            self.ratio,
            self.backed.name,
            self.backed.port,
            defaulted
        ));
        Ok(())
    }
}

#[test]
fn injects_config_values_into_component_fields_and_provider_args() {
    let default_config: Value = simple_starter_core::toml::from_str(
        r#"
[service]
name = "${SIMPLE_STARTER_VALUE_TEST_UNSET:fallback-service}"
port = 8080
enabled = true
tags = ["alpha", "beta"]

[service.nested]
ratio = 0.5
"#,
    )
    .unwrap();

    Application::new()
        .add_default_config(default_config)
        .set_main_loop_hook(drop)
        .run();

    assert_eq!(
        OBSERVED.lock().unwrap().as_deref(),
        Some("fallback-service|8080|true|alpha,beta|0.50|fallback-service|8080|none"),
        "#[value] 应把配置值直接绑定到组件字段与 provider 参数"
    );
}
