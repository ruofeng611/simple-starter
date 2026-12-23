# simple-starter-aop

Method-level AOP plugin for simple-starter: typed aspects that receive the original argument tuple and typed result, lightweight `before` / `after` aspects without argument/result access, and the `#[aspect]` / `#[advise]` macros.

## Usage

Register `AopPlugin` on the application (without it, `#[aspect]` registrations are not applied):

```rust
fn main() {
    simple_starter_core::Application::new()
        .register_plugin(simple_starter_aop::AopPlugin::new())
        .run();
}
```

Define the business trait, component and aspect:

```rust
use simple_starter_aop::{Around, MethodContext, aspect};
use simple_starter_core::{Injectable, anyhow, component};

#[async_trait]
pub trait Greeter: Injectable {
    async fn greet(&self, name: String, times: u8) -> anyhow::Result<String>;
}

#[component]
pub struct GreeterImpl;

#[aspect(advice = [AuditAspect])]
#[async_trait]
impl Greeter for GreeterImpl {
    #[advise(LogAspect)]
    async fn greet(&self, name: String, times: u8) -> anyhow::Result<String> {
        Ok(format!("{name}-{times}"))
    }

    async fn ping(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[component]
pub struct LogAspect;

#[async_trait]
impl Around for LogAspect {
    async fn around<A, R, F, Fut>(
        &self,
        ctx: &MethodContext<'_>,
        args: A,
        next: F,
    ) -> anyhow::Result<R>
    where
        A: std::fmt::Debug + Clone + Send + Sync + std::any::Any,
        R: std::fmt::Debug + Send + std::any::Any,
        F: FnOnce(A) -> Fut + Send,
        Fut: std::future::Future<Output = anyhow::Result<R>> + Send,
    {
        tracing::debug!(component = ctx.component, method = ctx.method, ?args);
        let result = next(args).await;
        tracing::debug!(?result);
        result
    }
}
```

## Semantics

- `#[aspect(advice = [A, B])]` applies global advice to every method of the impl (outer layers, in order);
- `#[advise(C, D)]` on a method adds method-level advice (inner layers, in order); duplicate types are applied once;
- `A` is the tuple of method arguments in declaration order; `R` is the original return type (`String` for `anyhow::Result<String>`);
- advice receives owned `args`, may inspect or modify it (via `Any::downcast_mut` for concrete access), calls `next(args)` once, and may inspect or modify the typed result;
- advice components are resolved by concrete type (via the framework's internal hidden adapter), independent of their component name; each advice type must have exactly one component instance;
- `MethodContext` carries the component instance name and method name for logging.

## Lightweight aspects (no argument/result access)

Use `#[aspect(mode = "simple", ...)]` with `SimpleAspect` (object-safe `before` / `after` hooks). Arguments and results are not boxed, cloned or inspected, so they need no `Clone`/`Debug`/`Any` bounds; methods still require `async`, `&self`, non-generic and `anyhow::Result<T>`:

```rust
#[component]
pub struct LogAspect;

#[async_trait]
impl SimpleAspect for LogAspect {
    async fn before(&self, ctx: &MethodContext<'_>) -> anyhow::Result<()> { Ok(()) }

    async fn after(
        &self,
        ctx: &MethodContext<'_>,
        error: Option<&anyhow::Error>,
    ) -> anyhow::Result<()> {
        if let Some(error) = error {
            tracing::warn!(?ctx, "failed: {error:#}");
        }
        Ok(())
    }
}

#[aspect(mode = "simple", advice = [LogAspect])]
#[async_trait]
impl Greeter for GreeterImpl {
    #[advise(TraceAspect)]
    async fn greet(&self, name: String, times: u8) -> anyhow::Result<String> {
        Ok(format!("{name}-{times}"))
    }
}
```

Order: global `before` → method `before` → target → method `after` (reverse) → global `after` (reverse). `after` receives `None` on success and `Some(&error)` on failure (borrowed, no clone; inspect with `to_string()`, `chain()`, or `downcast_ref::<T>()`). `before` errors veto the call; when a later `before` fails, already-entered `after` hooks receive `Some(&error)` for compensation. `after` errors turn a successful call into an error, while a method error takes precedence. A single impl uses one mode (typed or simple).

## Constraints

- `#[aspect]` must be the outermost attribute; the original impl must not carry `#[injectable]`;
- advised methods (or every method when global advice is present) must be `async`, take `&self`, be non-generic and return `anyhow::Result<T>`;
- typed aspects (`typed`): arguments must satisfy `Debug + Clone + Send + Sync + 'static` and results must satisfy `Debug + Send + 'static`; lightweight aspects (`simple`) have no such bounds;
- no retry (`next` is `FnOnce`);
- consumers inject by trait (`Arc<dyn Trait>`); concrete-type injection is unavailable;
- self-invocation inside the original type bypasses the proxy.

## Public API

- `Around`: typed advice protocol with argument/result access;
- `SimpleAspect`: lightweight `before` / `after(ctx, Option<&anyhow::Error>)` protocol without argument/result access;
- `MethodContext`: call identity shared by all aspect kinds;
- `AopPlugin`: plugin registration;
- `aspect` / `advise`: proc macros that generate proxies and select advice.

Proxy construction and registration plumbing is generated by the macros through the hidden `__private` module and is not part of the user-facing API. The `aspect` transformer is a `DefinitionTransformer` with `order = i32::MAX`; it runs after other transformers, so dynamically generated definitions of the target type are also proxied. `init` / `destroy` are forwarded to the original processor, declared-type lifecycle callbacks still run, and the condition snapshot registers both declared and runtime instance types (core-side generic support).
