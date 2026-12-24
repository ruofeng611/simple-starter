//! `#[value]` 缺少配置路径时，组件创建阶段应直接启动失败并报告路径。

use simple_starter_core::{Application, component};

#[component]
struct MissingValueConsumer {
    #[value("missing.config.value")]
    _value: String,
}

#[test]
fn fails_startup_when_config_path_is_missing() {
    let err = Application::new()
        .set_main_loop_hook(drop)
        .try_run()
        .expect_err("缺少配置路径应导致启动失败");
    let message = format!("{err:#}");
    assert!(
        message.contains("missing.config.value"),
        "错误应包含缺失的配置路径: {message}"
    );
}
