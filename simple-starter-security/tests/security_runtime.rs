//! Security 插件运行时行为：白名单放行、未认证 401、无权限 403、已授权放行，
//! 在真实 HTTP 服务上验证完整中间件链路。
//!
//! 使用自定义 `UserInfoProvider`：请求头 `x-user` 决定用户与资源集合。

use async_trait::async_trait;
use simple_starter_core::toml::{Value, from_str};
use simple_starter_core::{Application, component, injectable};
use simple_starter_security::{
    SecurityPlugin, UserContext, UserInfoProvider, security, security_controller, security_resource,
};
use simple_starter_web::axum::http;
use simple_starter_web::{WebPlugin, get, get_mapping, post, post_mapping, rest_controller};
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
                resource_ids: HashSet::from([
                    PROTECTED_RESOURCE_ID.to_string(),
                    "SecController::list_items".to_string(),
                    "SecController::create_item".to_string(),
                    "free_items_get".to_string(),
                    "free_items_post".to_string(),
                ]),
                is_disabled: false,
                expired_at: None,
                extra: None,
            }),
            Some("reader") => Some(UserContext {
                user_id: "reader".to_string(),
                resource_ids: HashSet::from([
                    "SecController::list_items".to_string(),
                    "free_items_get".to_string(),
                ]),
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

    #[get_mapping("/pub/info")]
    pub async fn pub_info(&self) -> String {
        "pub-info".to_string()
    }

    #[get_mapping("/pub_secret")]
    #[security_resource]
    pub async fn pub_secret(&self) -> String {
        "pub-secret".to_string()
    }

    #[get_mapping("/items")]
    #[security_resource]
    pub async fn list_items(&self) -> String {
        "items-list".to_string()
    }

    #[post_mapping("/items")]
    #[security_resource]
    pub async fn create_item(&self) -> String {
        "item-created".to_string()
    }
}

#[security(resource_id = "free_items_get")]
#[get("/free-items")]
async fn get_free_items() -> &'static str {
    "free-get"
}

#[security(resource_id = "free_items_post")]
#[post("/free-items")]
async fn post_free_items() -> &'static str {
    "free-post"
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// 连接服务（带就绪重试）并返回 (状态码, 原始响应文本)
fn http_request(method: &str, port: u16, path: &str, headers: &[(&str, &str)]) -> (u16, String) {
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

    let mut request = format!(
        "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\nContent-Length: 0\r\n"
    );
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

fn http_get(port: u16, path: &str, headers: &[(&str, &str)]) -> (u16, String) {
    http_request("GET", port, path, headers)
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
        .register_plugin(
            SecurityPlugin::new()
                .add_whitelist(Some("GET"), "/sec/public")
                .add_whitelist(Some("GET"), "/sec/pub/*"),
        )
        .add_default_config(config)
        .set_main_loop_hook(move |app| {
            // 白名单：无任何用户信息也应放行
            let whitelisted = http_get(port, "/sec/public", &[]);
            let pub_prefix_hit = http_get(port, "/sec/pub/info", &[]);
            // 白名单前缀边界：`/sec/pub/*` 不应误放行 `/sec/pub_secret`
            let pub_sibling_blocked = http_get(port, "/sec/pub_secret", &[]);
            // 受保护资源：未携带用户信息 → 401
            let unauth = http_get(port, "/sec/protected", &[]);
            // 受保护资源：用户有效但无资源权限 → 403
            let forbidden = http_get(port, "/sec/protected", &[("x-user", "nobody")]);
            // 受保护资源：用户拥有资源权限 → 200
            let authorized = http_get(port, "/sec/protected", &[("x-user", "admin")]);
            // 同路径多 HTTP 方法隔离：reader 仅有 GET 权限
            let same_path_get = http_request("GET", port, "/sec/items", &[("x-user", "reader")]);
            let same_path_post_denied =
                http_request("POST", port, "/sec/items", &[("x-user", "reader")]);
            let same_path_post_ok =
                http_request("POST", port, "/sec/items", &[("x-user", "admin")]);
            let free_get = http_request("GET", port, "/free-items", &[("x-user", "reader")]);
            let free_post_denied =
                http_request("POST", port, "/free-items", &[("x-user", "reader")]);

            let mut responses = RESPONSES.lock().unwrap();
            responses.push(("whitelisted".to_string(), whitelisted.0, whitelisted.1));
            responses.push((
                "pub_prefix_hit".to_string(),
                pub_prefix_hit.0,
                pub_prefix_hit.1,
            ));
            responses.push((
                "pub_sibling_blocked".to_string(),
                pub_sibling_blocked.0,
                pub_sibling_blocked.1,
            ));
            responses.push(("unauth".to_string(), unauth.0, unauth.1));
            responses.push(("forbidden".to_string(), forbidden.0, forbidden.1));
            responses.push(("authorized".to_string(), authorized.0, authorized.1));
            responses.push((
                "same_path_get".to_string(),
                same_path_get.0,
                same_path_get.1,
            ));
            responses.push((
                "same_path_post_denied".to_string(),
                same_path_post_denied.0,
                same_path_post_denied.1,
            ));
            responses.push((
                "same_path_post_ok".to_string(),
                same_path_post_ok.0,
                same_path_post_ok.1,
            ));
            responses.push(("free_get".to_string(), free_get.0, free_get.1));
            responses.push((
                "free_post_denied".to_string(),
                free_post_denied.0,
                free_post_denied.1,
            ));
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
    assert_eq!(status("pub_prefix_hit"), 200, "白名单前缀子路径应放行");
    assert_eq!(
        status("pub_sibling_blocked"),
        401,
        "白名单 `/sec/pub/*` 不应误放行同前缀路径 `/sec/pub_secret`"
    );
    assert_eq!(status("unauth"), 401, "缺少用户信息应返回 401");
    assert_eq!(status("forbidden"), 403, "无资源权限应返回 403");
    assert_eq!(status("authorized"), 200, "有资源权限应放行");
    assert_eq!(status("same_path_get"), 200, "同路径 GET 应按独立资源放行");
    assert_eq!(
        status("same_path_post_denied"),
        403,
        "同路径 POST 应校验 POST 对应资源权限"
    );
    assert_eq!(status("same_path_post_ok"), 200, "拥有 POST 权限应放行");
    assert_eq!(status("free_get"), 200, "自由函数同路径 GET 应放行");
    assert_eq!(
        status("free_post_denied"),
        403,
        "自由函数同路径 POST 应独立鉴权"
    );
}
