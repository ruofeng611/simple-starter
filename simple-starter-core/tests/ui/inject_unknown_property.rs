#![allow(dead_code)]

use simple_starter_core::component;

struct Dep;

#[component]
struct BrokenInject {
    #[inject(nam = "dep")]
    dep: std::sync::Arc<Dep>,
}

fn main() {}
