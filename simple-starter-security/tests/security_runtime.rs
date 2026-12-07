//! Security 插件运行时行为：白名单放行、未认证 401、无权限 403、已授权放行，
//! 在真实 HTTP 服务上验证完整中间件链路。
//!
//! 使用自定义 `UserInfoProvider`：请求头 `x-user` 决定用户与资源集合。

use async_trait::async_trait;
use simple_starter_core::toml::{Value, from_str};
use simple_starter_core::{Application, component, injectable};
use simple_starter_security::{
    SecurityPlugin, UserContext, UserInfoProvider, security_controller, security_resource,
};
use simple_starter_web::axum::http;
use simple_starter_web::{WebPlugin, get_mapping, rest_controller};
use std::collections::HashSet;
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::Duration;

const PROTECTED_RESOURCE_ID: &str = "SecController::protected";

static RESPONSES: Mutex<Vec<(String, u16, String)>> = Mutex::new(Vec::new());

#[component]
struct TestUserInfoProvider;

#[injectable]
#[async_trait]
impl UserInfoProvider for TestUserInfoProvider {
    async fn get_user_context(&self, parts: &http::request::Parts) -> Option<UserContext> {
        match parts.headers.get("x-user").and_then(|v| v.to_str().ok()) {
            None => None,
            Some("admin") => Some(UserContext {
                user_id: "admin".to_string(),
                resource_ids: HashSet::from([PROTECTED_RESOURCE_ID.to_string()]),
                is_disabled: false,
                expired_at: None,
                extra: None,
            }),
            Some(other) => Some(UserContext {
                user_id: other.to_string(),
                resource_ids: HashSet::new(),
                is_disabled: false,
                expired_at: None,
                extra: None,
            }),
        }
    }
}

#[component]
struct SecController;

#[security_controller]
#[rest_controller("/sec")]
impl SecController {
    #[get_mapping("/protected")]
    #[security_resource]
    pub async fn protected(&self) -> String {
        "secret".to_string()
    }

    #[get_mapping("/public")]
    pub async fn public(&self) -> String {
        "public".to_string()
    }
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// 连接服务（带就绪重试）并返回 (状态码, 原始响应文本)
fn http_get(port: u16, path: &str, headers: &[(&str, &str)]) -> (u16, String) {
    let mut stream = None;
    for _ in 0..200 {
        match TcpStream::connect(("127.0.0.1", port)) {
            Ok(s) => {
                stream = Some(s);
                break;
            }
            Err(_) => std::thread::sleep(Duration::from_millis(25)),
        }
    }
    let mut stream = stream.expect("Web 服务在等待窗口内未就绪");
    stream
        .set_read_timeout(Some(Duration::from_secs(5)))
        .unwrap();

    let mut request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n");
    for (name, value) in headers {
        request.push_str(&format!("{name}: {value}\r\n"));
    }
    request.push_str("\r\n");
    stream.write_all(request.as_bytes()).unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    let text = String::from_utf8_lossy(&raw).into_owned();
    let status = text
        .split_whitespace()
        .nth(1)
        .and_then(|code| code.parse().ok())
        .unwrap_or_else(|| panic!("无法解析 HTTP 状态行: {text}"));
    (status, text)
}

#[test]
fn enforces_whitelist_authentication_and_permissions() {
    assert!(
        SecurityPlugin::collect_resources()
            .iter()
            .any(|e| e.resource_id == PROTECTED_RESOURCE_ID),
        "security_resource 应在编译期收集到资源条目"
    );

    let port = free_port();
    let config: Value = from_str(&format!(
        r#"
        [logger]
        level = "ERROR"

        [web]
        binding = "127.0.0.1"
        port = {port}
        "#
    ))
    .unwrap();

    Application::new()
        .register_plugin(WebPlugin::new())
        .register_plugin(SecurityPlugin::new().add_whitelist(Some("GET"), "/sec/public"))
        .add_default_config(config)
        .set_main_loop_hook(move |app| {
            // 白名单：无任何用户信息也应放行
            let whitelisted = http_get(port, "/sec/public", &[]);
            // 受保护资源：未携带用户信息 → 401
            let unauth = http_get(port, "/sec/protected", &[]);
            // 受保护资源：用户有效但无资源权限 → 403
            let forbidden = http_get(port, "/sec/protected", &[("x-user", "nobody")]);
            // 受保护资源：用户拥有资源权限 → 200
            let authorized = http_get(port, "/sec/protected", &[("x-user", "admin")]);

            let mut responses = RESPONSES.lock().unwrap();
            responses.push(("whitelisted".to_string(), whitelisted.0, whitelisted.1));
            responses.push(("unauth".to_string(), unauth.0, unauth.1));
            responses.push(("forbidden".to_string(), forbidden.0, forbidden.1));
            responses.push(("authorized".to_string(), authorized.0, authorized.1));
            drop(responses);

            drop(app);
        })
        .run();

    let responses = RESPONSES.lock().unwrap();
    let status = |name: &str| {
        responses
            .iter()
            .find(|(n, _, _)| n == name)
            .map(|(_, s, _)| *s)
            .unwrap_or_else(|| panic!("缺少 {name} 的响应记录"))
    };

    let whitelisted_body = &responses
        .iter()
        .find(|(n, _, _)| n == "whitelisted")
        .unwrap()
        .2;
    assert_eq!(
        status("whitelisted"),
        200,
        "白名单路径应放行: {whitelisted_body}"
    );
    assert!(
        whitelisted_body.contains("public"),
        "白名单路径响应错误: {whitelisted_body}"
    );
    assert_eq!(status("unauth"), 401, "缺少用户信息应返回 401");
    assert_eq!(status("forbidden"), 403, "无资源权限应返回 403");
    assert_eq!(status("authorized"), 200, "有资源权限应放行");
}
