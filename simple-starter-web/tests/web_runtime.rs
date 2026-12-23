//! Web 插件运行时行为：编译期收集的路由与手动路由在真实 HTTP 服务上可访问，
//! 且统一挂载在 `web.base_path` 之下。
//!
//! 通过回环 TCP 发送原始 HTTP/1.1 请求验证（不引入额外客户端依赖）。

use simple_starter_core::toml::{Value, from_str};
use simple_starter_core::{Application, component};
use simple_starter_web::{WebPlugin, axum, get_mapping, post_mapping, rest_controller};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::Mutex;
use std::time::Duration;

static RESPONSES: Mutex<Vec<(String, u16, String)>> = Mutex::new(Vec::new());

#[component]
struct HelloController;

#[rest_controller("/hello")]
impl HelloController {
    #[get_mapping("/world")]
    pub async fn world(&self) -> String {
        "hello-world".to_string()
    }
}

#[component]
struct QualifiedController;

#[rest_controller("/q")]
impl QualifiedController {
    #[simple_starter_web::get_mapping("/pong")]
    pub async fn pong(&self) -> String {
        "qualified-ok".to_string()
    }
}

// 两个控制器使用相同的固定 handler 名，各自 const 块隔离作用域，路由互不覆盖
#[component]
struct Httpserver;

#[rest_controller("/a")]
impl Httpserver {
    #[get_mapping("/ping")]
    pub async fn ping(&self) -> String {
        "a-pong".to_string()
    }
}

#[component]
#[allow(clippy::upper_case_acronyms)]
struct HTTPServer;

#[rest_controller("/b")]
impl HTTPServer {
    #[get_mapping("/ping")]
    pub async fn ping(&self) -> String {
        "b-pong".to_string()
    }
}

#[derive(serde::Deserialize)]
struct EchoPayload {
    name: String,
    count: i64,
}

#[component]
struct ExtractorController;

#[rest_controller("/extract")]
impl ExtractorController {
    #[get_mapping("/tuple/{first}/{second}")]
    pub async fn tuple(
        &self,
        axum::extract::Path((first, second)): axum::extract::Path<(String, String)>,
    ) -> String {
        format!("{first}:{second}")
    }

    #[post_mapping("/json")]
    pub async fn json(&self, payload: axum::extract::Json<EchoPayload>) -> String {
        format!("{}:{}", payload.name, payload.count)
    }
}

fn free_port() -> u16 {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.local_addr().unwrap().port()
}

/// 连接服务（带就绪重试）并返回 (状态码, 原始响应文本)
fn http_request(port: u16, request: &str) -> (u16, String) {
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

fn http_get(port: u16, path: &str) -> (u16, String) {
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    http_request(port, &request)
}

fn http_post_json(port: u16, path: &str, body: &str) -> (u16, String) {
    let request = format!(
        "POST {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
        body.len()
    );
    http_request(port, &request)
}

#[test]
fn serves_collected_and_manual_routes_under_base_path() {
    let port = free_port();
    let web_plugin = WebPlugin::new().add_manual_router_factory(|| {
        axum::Router::new().route("/manual", axum::routing::get(|| async { "manual-ok" }))
    });

    let config: Value = from_str(&format!(
        r#"
        [logger]
        level = "ERROR"

        [web]
        binding = "127.0.0.1"
        port = {port}
        base_path = "/api"
        "#
    ))
    .unwrap();

    Application::new()
        .register_plugin(web_plugin)
        .add_default_config(config)
        .set_main_loop_hook(move |app| {
            let collected = http_get(port, "/api/hello/world");
            let outside = http_get(port, "/hello/world");
            let manual = http_get(port, "/api/manual");
            let qualified = http_get(port, "/api/q/pong");
            let first_collision = http_get(port, "/api/a/ping");
            let second_collision = http_get(port, "/api/b/ping");
            let extract_tuple = http_get(port, "/api/extract/tuple/alpha/beta");
            let extract_json =
                http_post_json(port, "/api/extract/json", r#"{"name":"demo","count":3}"#);

            let mut responses = RESPONSES.lock().unwrap();
            responses.push(("collected".to_string(), collected.0, collected.1));
            responses.push(("outside".to_string(), outside.0, outside.1));
            responses.push(("manual".to_string(), manual.0, manual.1));
            responses.push(("qualified".to_string(), qualified.0, qualified.1));
            responses.push((
                "first_collision".to_string(),
                first_collision.0,
                first_collision.1,
            ));
            responses.push((
                "second_collision".to_string(),
                second_collision.0,
                second_collision.1,
            ));
            responses.push((
                "extract_tuple".to_string(),
                extract_tuple.0,
                extract_tuple.1,
            ));
            responses.push(("extract_json".to_string(), extract_json.0, extract_json.1));
            drop(responses);

            drop(app);
        })
        .run();

    let responses = RESPONSES.lock().unwrap();
    let find = |name: &str| {
        responses
            .iter()
            .find(|(n, _, _)| n == name)
            .unwrap_or_else(|| panic!("缺少 {name} 的响应记录"))
    };

    let (_, collected_status, collected_body) = find("collected");
    assert_eq!(*collected_status, 200, "收集路由应可访问: {collected_body}");
    assert!(
        collected_body.contains("hello-world"),
        "响应应包含 handler 返回值: {collected_body}"
    );

    let (_, outside_status, _) = find("outside");
    assert_eq!(*outside_status, 404, "base_path 之外的同名路径不应命中");

    let (_, manual_status, manual_body) = find("manual");
    assert_eq!(*manual_status, 200, "手动路由应可访问: {manual_body}");
    assert!(
        manual_body.contains("manual-ok"),
        "手动路由响应错误: {manual_body}"
    );

    let (_, qualified_status, qualified_body) = find("qualified");
    assert_eq!(
        *qualified_status, 200,
        "限定路径属性应被 rest_controller 识别: {qualified_body}"
    );
    assert!(
        qualified_body.contains("qualified-ok"),
        "限定路径路由响应错误: {qualified_body}"
    );

    let (_, first_status, first_body) = find("first_collision");
    assert_eq!(
        *first_status, 200,
        "第一个 controller 路由应可访问: {first_body}"
    );
    assert!(
        first_body.contains("a-pong"),
        "第一个 controller 响应错误: {first_body}"
    );

    let (_, second_status, second_body) = find("second_collision");
    assert_eq!(
        *second_status, 200,
        "第二个 controller 路由应可访问: {second_body}"
    );
    assert!(
        second_body.contains("b-pong"),
        "第二个 controller 响应错误: {second_body}"
    );

    let (_, extract_tuple_status, extract_tuple_body) = find("extract_tuple");
    assert_eq!(
        *extract_tuple_status, 200,
        "嵌套解构提取器路由应可访问: {extract_tuple_body}"
    );
    assert!(
        extract_tuple_body.contains("alpha:beta"),
        "嵌套解构参数重写与 handler 调用应一致: {extract_tuple_body}"
    );

    let (_, extract_json_status, extract_json_body) = find("extract_json");
    assert_eq!(
        *extract_json_status, 200,
        "标识符形式 Json 提取器路由应可访问: {extract_json_body}"
    );
    assert!(
        extract_json_body.contains("demo:3"),
        "Json 提取器参数应作为内部值传给原方法: {extract_json_body}"
    );
}
