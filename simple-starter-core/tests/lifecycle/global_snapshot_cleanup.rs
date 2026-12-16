//! 启动早期失败（如日志初始化失败）时，也必须清理已安装的全局配置快照，
//! 避免残留冻结态导致同进程后续重启 `Application` 失败。

use simple_starter_core::toml::{Value, from_str};
use simple_starter_core::{Application, app_config};
use std::sync::atomic::{AtomicBool, Ordering};

#[test]
fn clears_config_snapshot_when_startup_fails_before_runtime() {
    let invalid_logger_cfg: Value = from_str(
        r#"
        [app]
        enable_global_snapshot = true

        [logger]
        level = "INVALID_LEVEL"
        "#,
    )
    .unwrap();

    // 第一次启动在 init_tracing 阶段失败并返回 Err，此时 tokio_runtime 尚未初始化
    let result = Application::new()
        .add_default_config(invalid_logger_cfg)
        .set_main_loop_hook(drop)
        .try_run();

    assert!(result.is_err(), "启动失败应通过 try_run 返回 Err");
    assert!(app_config().is_none(), "启动早退后全局配置快照应已被清理");

    // 验证同进程再次开启全局快照启动不会因残留快照 panic
    let valid_cfg: Value = from_str(
        r#"
        [app]
        enable_global_snapshot = true

        [logger]
        level = "ERROR"
        "#,
    )
    .unwrap();

    static STARTED: AtomicBool = AtomicBool::new(false);
    Application::new()
        .add_default_config(valid_cfg)
        .set_main_loop_hook(|app| {
            STARTED.store(app_config().is_some(), Ordering::SeqCst);
            drop(app);
        })
        .run();

    assert!(
        STARTED.load(Ordering::SeqCst),
        "清理后应可重新安装全局配置快照"
    );
    assert!(app_config().is_none(), "正常退出后全局配置快照应已清空");
}
