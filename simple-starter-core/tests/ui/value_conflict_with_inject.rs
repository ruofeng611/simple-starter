#![allow(dead_code)]

use simple_starter_core::component;

#[component]
struct ConflictingBinding {
    #[inject]
    #[value("app.name")]
    name: String,
}

fn main() {}
