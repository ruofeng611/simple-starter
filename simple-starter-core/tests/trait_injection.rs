//! trait object 注入：唯一实现按 `Arc<dyn Trait>` 注入，多实现按 `Vec<Arc<dyn Trait>>` 全量收集。

use simple_starter_core::{Application, Injectable, anyhow, component, injectable};
use std::sync::{Arc, Mutex};

static OBSERVED: Mutex<Option<String>> = Mutex::new(None);

fn record(value: String) {
    *OBSERVED.lock().unwrap() = Some(value);
}

trait SingleService: Injectable {
    fn label(&self) -> &'static str;
}

#[component]
struct OnlyImpl;

#[injectable]
impl SingleService for OnlyImpl {
    fn label(&self) -> &'static str {
        "only"
    }
}

trait MultiService: Injectable {
    fn label(&self) -> &'static str;
}

#[component]
struct Alpha;

#[component]
struct Beta;

#[injectable]
impl MultiService for Alpha {
    fn label(&self) -> &'static str {
        "alpha"
    }
}

#[injectable]
impl MultiService for Beta {
    fn label(&self) -> &'static str {
        "beta"
    }
}

#[component(init_method = "init")]
struct Consumer {
    #[inject]
    single: Arc<dyn SingleService>,
    #[inject]
    multi: Vec<Arc<dyn MultiService>>,
}

impl Consumer {
    async fn init(&self) -> anyhow::Result<()> {
        let mut names: Vec<&str> = self.multi.iter().map(|service| service.label()).collect();
        names.sort_unstable();
        record(format!("{}|{}", self.single.label(), names.join(",")));
        Ok(())
    }
}

#[test]
fn resolves_unique_and_all_trait_impls() {
    Application::new().set_main_loop_hook(drop).run();

    assert_eq!(
        OBSERVED.lock().unwrap().as_deref(),
        Some("only|alpha,beta"),
        "唯一实现与多实现的 trait 注入结果不符"
    );
}
