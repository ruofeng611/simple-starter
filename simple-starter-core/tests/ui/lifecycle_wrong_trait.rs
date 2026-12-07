#![allow(dead_code)]

use simple_starter_core::lifecycle;

struct Foo;

trait NotLifecycle {
    fn touch(&self);
}

#[lifecycle]
impl NotLifecycle for Foo {
    fn touch(&self) {}
}

fn main() {}
