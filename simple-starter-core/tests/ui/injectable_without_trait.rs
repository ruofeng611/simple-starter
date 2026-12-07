#![allow(dead_code)]

use simple_starter_core::injectable;

struct Foo;

#[injectable]
impl Foo {
    fn hello(&self) {}
}

fn main() {}
