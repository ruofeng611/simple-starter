#![allow(dead_code)]

use simple_starter_core::provider;

#[provider]
fn takes_plain_string(name: String) -> String {
    name
}

fn main() {}
