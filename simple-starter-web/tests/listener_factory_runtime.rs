//! 自定义 TcpListenerFactory 场景：主机名绑定由工厂自行解析，端口 0 由操作系统分配；
//! 框架将主机名与端口原样交给工厂，启动后服务可在实际端口上访问。

use simple_starter_core::toml::{Value, from_str};
use simple_starter_core::{Application, anyhow, component, injectable};
use simple_starter_web::{TcpListenerFactory, WebPlugin, axum};
use std::io::{Read, Write};
use std::net::TcpStream;
use std::sync::Mutex;
use std::time::Duration;

static OBSERVED: Mutex<(Option<String>, Option<u16>)> = Mutex::new((None, None));
static RESPONSE: Mutex<String> = Mutex::new(String::new());

#[component]
struct HostBindingListenerFactory;

#[injectable]
#[async_trait::async_trait]
impl TcpListenerFactory for HostBindingListenerFactory {
    async fn bind(&self, host: &str, port: u16) -> anyhow::Result<tokio::net::TcpListener> {
        let listener = tokio::net::TcpListener::bind(("127.0.0.1", port)).await?;
        let bound_port = listener.local_addr()?.port();
        let mut observed = OBSERVED.lock().unwrap();
        observed.0 = Some(host.to_string());
        observed.1 = Some(bound_port);
        Ok(listener)
    }
}

fn http_get(port: u16, path: &str) -> String {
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
    let request =
        format!("GET {path} HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
    stream.write_all(request.as_bytes()).unwrap();

    let mut raw = Vec::new();
    stream.read_to_end(&mut raw).unwrap();
    String::from_utf8_lossy(&raw).into_owned()
}

#[test]
fn custom_listener_factory_receives_hostname_and_binds_ephemeral_port() {
    let web_plugin = WebPlugin::new().add_manual_router_factory(|| {
        axum::Router::new().route("/health", axum::routing::get(|| async { "health-ok" }))
    });

    let config: Value = from_str(
        r#"
        [logger]
        level = "ERROR"

        [web]
        binding = "localhost"
        port = 0
        "#,
    )
    .unwrap();

    Application::new()
        .register_plugin(web_plugin)
        .add_default_config(config)
        .set_main_loop_hook(move |app| {
            let mut bound_port = None;
            for _ in 0..200 {
                if let Some(port) = OBSERVED.lock().unwrap().1 {
                    bound_port = Some(port);
                    break;
                }
                std::thread::sleep(Duration::from_millis(25));
            }
            let port = bound_port.expect("监听器未在等待窗口内完成绑定");
            let response = http_get(port, "/health");
            *RESPONSE.lock().unwrap() = response;
            drop(app);
        })
        .run();

    let observed = OBSERVED.lock().unwrap();
    assert_eq!(observed.0.as_deref(), Some("localhost"));
    assert!(observed.1.is_some_and(|port| port != 0));
    let response = RESPONSE.lock().unwrap();
    assert!(
        response.starts_with("HTTP/1.1 200"),
        "自定义监听器工厂启动的服务应可访问: {response}"
    );
    assert!(
        response.contains("health-ok"),
        "响应应包含 handler 返回值: {response}"
    );
}
