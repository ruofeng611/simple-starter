//! 配置环境变量占位符：合并后展开、默认值与转义、缺失必填变量启动失败。

use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use simple_starter_core::toml::Value;
use simple_starter_core::{Application, get_config_value_by_path};

struct TempConfigDir(PathBuf);

impl TempConfigDir {
    fn new() -> Self {
        let path = std::env::temp_dir().join(format!(
            "simple-starter-placeholder-test-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        fs::create_dir_all(&path).unwrap();
        Self(path)
    }

    fn write_application(&self, content: &str) {
        fs::write(self.0.join("application.toml"), content).unwrap();
    }
}

impl Drop for TempConfigDir {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.0);
    }
}

fn placeholder(name: &str) -> String {
    format!("${{{name}}}")
}

#[test]
fn expands_placeholders_after_merge_and_fails_on_missing_required_var() {
    let config_dir = TempConfigDir::new();
    let suffix = std::process::id();
    let app_name_var = format!("SIMPLE_STARTER_TEST_{suffix}_APP_NAME");
    let db_user_var = format!("SIMPLE_STARTER_TEST_{suffix}_DB_USER");
    let db_password_var = format!("SIMPLE_STARTER_TEST_{suffix}_DB_PASSWORD");
    let missing_var = format!("SIMPLE_STARTER_TEST_{suffix}_MISSING");
    let unset_default_var = format!("SIMPLE_STARTER_TEST_{suffix}_UNSET_DEFAULT");

    // SAFETY: 本测试独占独立测试二进制进程；先设置环境变量再启动 Application，之后不再并发修改。
    unsafe {
        std::env::set_var("SIMPLE_STARTER_CONFIG_DIR", &config_dir.0);
        std::env::set_var(&app_name_var, "simple-starter-test-app");
        std::env::set_var(&db_user_var, "test_user");
        std::env::set_var(&db_password_var, "s3cr3t$value");
    }

    // 1. 必填占位符缺少环境变量：启动失败并指出配置路径与环境变量名
    config_dir.write_application(&format!(
        "[database]\npassword = \"{}\"\n",
        placeholder(&missing_var)
    ));
    let err = Application::new()
        .set_main_loop_hook(drop)
        .try_run()
        .expect_err("缺失必填环境变量应导致启动失败");
    let message = format!("{err:#}");
    assert!(
        message.contains(&missing_var),
        "错误应包含环境变量名: {message}"
    );
    assert!(
        message.contains("database.password"),
        "错误应包含配置路径: {message}"
    );

    // 2. 合并后展开：高层配置覆盖掉的占位符不报错；默认值、转义与数组内字符串均生效
    config_dir.write_application(&format!(
        r#"[app]
name = "{app_name}"

[database]
password = "{password}"
overridden = "plain"
url = "postgres://{db_user}:{password}@localhost/app"
dsn = "${{{unset_default_var}:sqlite:///tmp/default.db}}"
literal = "$${{{app_name_placeholder}}}"
price = "$5 value"

[servers]
hosts = ["{app_name}", "plain"]
"#,
        app_name = placeholder(&app_name_var),
        password = placeholder(&db_password_var),
        db_user = placeholder(&db_user_var),
        unset_default_var = unset_default_var,
        app_name_placeholder = app_name_var,
    ));

    let overridden_default: Value = simple_starter_core::toml::from_str(&format!(
        "[database]\noverridden = \"{}\"\n",
        placeholder(&missing_var)
    ))
    .unwrap();

    let captured = Arc::new(Mutex::new(None));
    let captured_in_hook = Arc::clone(&captured);
    let result = Application::new()
        .add_default_config(overridden_default)
        .set_main_loop_hook(move |app| {
            *captured_in_hook.lock().unwrap() = Some(app.context().config().clone());
            drop(app);
        })
        .try_run();
    assert!(result.is_ok(), "占位符解析应成功: {result:?}");

    let config = captured
        .lock()
        .unwrap()
        .take()
        .expect("主循环钩子应捕获合并后的配置");
    let get_str = |path: &str| {
        get_config_value_by_path(&config, path)
            .and_then(Value::as_str)
            .map(str::to_owned)
    };

    assert_eq!(
        get_str("app.name").as_deref(),
        Some("simple-starter-test-app")
    );
    assert_eq!(
        get_str("database.password").as_deref(),
        Some("s3cr3t$value")
    );
    assert_eq!(
        get_str("database.url").as_deref(),
        Some("postgres://test_user:s3cr3t$value@localhost/app")
    );
    assert_eq!(
        get_str("database.dsn").as_deref(),
        Some("sqlite:///tmp/default.db")
    );
    let expected_literal = placeholder(&app_name_var);
    assert_eq!(
        get_str("database.literal").as_deref(),
        Some(expected_literal.as_str())
    );
    assert_eq!(get_str("database.price").as_deref(), Some("$5 value"));
    assert_eq!(get_str("database.overridden").as_deref(), Some("plain"));

    let hosts = get_config_value_by_path(&config, "servers.hosts")
        .and_then(Value::as_array)
        .expect("servers.hosts should be an array");
    assert_eq!(
        hosts.first().and_then(Value::as_str),
        Some("simple-starter-test-app")
    );
}
