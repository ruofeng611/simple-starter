//! `#[provider]` 函数形态：同步/异步 × 直接返回 `T` / `Result<T, E>`。

use simple_starter_core::{Application, anyhow, component, provider};
use std::sync::{Arc, Mutex};

static OBSERVED: Mutex<Option<&'static str>> = Mutex::new(None);

fn record(value: &'static str) {
    *OBSERVED.lock().unwrap() = Some(value);
}

struct SyncDirect;
struct SyncResult;
struct SyncIoResult;
struct AsyncDirect;
struct AsyncResult;

#[provider]
fn sync_direct() -> SyncDirect {
    SyncDirect
}

#[provider]
fn sync_result() -> anyhow::Result<SyncResult> {
    Ok(SyncResult)
}

#[provider]
fn sync_io_result() -> Result<SyncIoResult, std::io::Error> {
    Ok(SyncIoResult)
}

#[provider]
async fn async_direct() -> AsyncDirect {
    AsyncDirect
}

#[provider]
async fn async_result() -> anyhow::Result<AsyncResult> {
    Ok(AsyncResult)
}

#[component(init_method = "init")]
struct ProviderConsumer {
    #[inject]
    _sync_direct: Arc<SyncDirect>,
    #[inject]
    _sync_result: Arc<SyncResult>,
    #[inject]
    _sync_io_result: Arc<SyncIoResult>,
    #[inject]
    _async_direct: Arc<AsyncDirect>,
    #[inject]
    _async_result: Arc<AsyncResult>,
}

impl ProviderConsumer {
    async fn init(&self) -> anyhow::Result<()> {
        record("injected");
        Ok(())
    }
}

#[test]
fn supports_sync_async_and_result_or_direct_returns() {
    Application::new().set_main_loop_hook(drop).run();

    assert_eq!(
        *OBSERVED.lock().unwrap(),
        Some("injected"),
        "四种 provider 形态都应完成创建并注入消费者"
    );
}
