# simple-starter

English | [简体中文](README.zh-CN.md)

> **Experimental status and unsafe boundaries**
>
> - This is a 0.x experimental release; the public API may change in breaking ways.
> - Trait injection reconstructs `Arc<dyn Trait>` by recording the vtable and the data pointer at the moment of trait object coercion, which relies on the current fat-pointer layout of Rust. That layout is neither a language-standard guarantee nor a stable ABI — run the tests before upgrading the compiler.
> - A reconstructed vtable is valid only inside the current process; it must never be persisted or passed across processes.

**simple-starter** is a modular startup framework for Rust applications. It provides a mechanism built on **macros** and **dependency injection (DI)** that automatically manages component lifecycles, dependencies, configuration loading, Web route registration and security checks, so that you can focus on implementing business logic.

## Key features

- **Automatic dependency injection**: three ways to register a component — `#[component]`, `#[provider]` and `#[configuration]` — with injection by type or by name
- **Trait object injection**: `#[injectable]` + `#[inject]` support `Arc<dyn Trait>` (the unique implementation), a name-selected implementation, and `Vec<Arc<dyn Trait>>` (collect every implementation)
- **Smart lifecycle management**: computes the component dependency topology automatically, runs create → init in order, and destroys in reverse order on exit
- **Conditional registration**: `condition = ComponentCondition::on_missing_trait::<dyn T>()` enables the "default implementation + user override" pattern
- **Definition transformation**: plugins can add, remove or replace component definitions from configuration before creation (e.g. one component group per configured datasource)
- **Method-level AOP**: `#[aspect]` + `#[advise]` generate a proxy with both typed aspects (`Around`: access to the original argument tuple and typed result) and lightweight aspects (`mode = "simple"` / `SimpleAspect`: `before` / `after`, failure error available, no extra bounds); consumers keep injecting `Arc<dyn Trait>` (provided by the `simple-starter-aop` plugin)
- **Distributed routing**: Web routes are defined where they belong and collected automatically at startup — no central mounting required
- **Declarative scheduled jobs**: `#[cron_job]` / `#[scheduled]` turn free functions or component methods into scheduled jobs whose triggers can be overridden by configuration (provided by the `simple-starter-schedule` plugin)
- **Layered configuration system**: `application.toml` merged automatically with multi-environment profiles
- **Plugin system**: a three-phase `assemble` / `components_ready` / `finalize` lifecycle, with collaboration decoupled through extension storage during assembly
- **Event system**: Spring-style event publishing and listening; listeners are collected automatically and dispatched in buckets by event type
- **Security capabilities**: compile-time resource collection, runtime whitelist, user authentication and permission checks

## Module navigation

| Module | Description | Docs |
|---|---|---|
| **simple-starter-core** | Runtime core: component model, dependency injection, plugin system, configuration management, event system | [README](./simple-starter-core/README.md) |
| **simple-starter-macro** | Procedural macro collection: code expansion for declarative annotations such as component registration, dependency injection and route mounting | [README](./simple-starter-macro/README.md) |
| **simple-starter-aop** | AOP plugin: typed method-level aspects with argument/result access and lightweight `before` / `after` aspects (`#[aspect]` / `#[advise]`) | [README](./simple-starter-aop/README.md) |
| **simple-starter-web** | Web plugin: Axum integration, automatic route collection, unified JSON responses, listener extensions | [README](./simple-starter-web/README.md) |
| **simple-starter-security** | Security plugin: compile-time resource collection, whitelist bypass, user authentication and permission checks | [README](./simple-starter-security/README.md) |
| **simple-starter-schedule** | Scheduled job plugin: declarative job registration, configuration-driven triggers, graceful shutdown | [README](./simple-starter-schedule/README.md) |

## Module responsibilities and dependencies

```
simple-starter-macro (pure procedural macros, depends on no module)
        ↑
simple-starter-core (runtime engine, depends on and re-exports the core macros)
        ↑
        ├── simple-starter-aop (AOP plugin, depends on core + macro)
        ├── simple-starter-web (Axum Web integration, depends on core + macro)
        ├── simple-starter-security (security middleware, depends on core + web)
        └── simple-starter-schedule (scheduled job plugin, depends on core + macro)
```

- **simple-starter-core**: the engine at the heart of the framework; it depends on no business module. It depends on and re-exports the core macros, so depending on core alone is enough to use macros such as `#[component]`.
- **simple-starter-macro**: a pure procedural macro crate. The code it expands references the runtime through absolute paths (`::simple_starter_core::...`, `::simple_starter_aop::...`, `::simple_starter_web::...`, `::simple_starter_schedule::...`) and has zero dependencies of its own. Note: a procedural macro crate can only export macros; regular types are exported by their respective modules.
- **simple-starter-aop**: depends on core + macro and re-exports the AOP macros (`#[aspect]` / `#[advise]`); register `AopPlugin` to enable aspect proxying.
- **simple-starter-web**: depends on core and re-exports the Web-related macros.
- **simple-starter-security**: depends on core + web and re-exports the security-related macros.
- **simple-starter-schedule**: depends on core and re-exports the scheduled job macros (`#[cron_job]` / `#[scheduled]`).

Dependency rules on the user side: depend only on `simple-starter-core` for the core capabilities (components, DI, events); depend on `simple-starter-aop` for method-level AOP (and register `AopPlugin`); depend on `simple-starter-schedule` for scheduled jobs; depend on `simple-starter-web` for Web route macros; depend on `simple-starter-security` for security macros. None of them requires a direct dependency on `simple-starter-macro`.

## Quick start

A minimal Web application:

```rust
use simple_starter_core::{component, inject};
use simple_starter_core::Application;
use simple_starter_web::{get_mapping, json_response_wrap, rest_controller, JsonResponse, WebPlugin};
use std::sync::Arc;

// Business component: registered automatically, lifecycle managed by the framework
#[component]
struct GreetingService;

// Controller component: dependencies assembled automatically via #[inject]
#[component]
struct HelloController {
    #[inject]
    greeting: Arc<GreetingService>,
}

// REST controller: block-level route registration on the impl block
#[rest_controller("/api")]
impl HelloController {
    #[get_mapping("/hello")]
    async fn hello(&self) -> JsonResponse {
        json_response_wrap!(message = "success", { Ok("hello world".to_string()) })
    }
}

fn main() {
    Application::new()
        .register_plugin(WebPlugin::new())
        .run();
}
```

> Every module README ships a complete example (component injection, trait object injection, plugin collaboration, Web routing, security checks, event system) that you can follow to build your own application.

## Directory layout

```
simple-starter/
├── simple-starter-core/      # Runtime core (the key module — see its README)
├── simple-starter-macro/     # Procedural macro collection
├── simple-starter-aop/       # AOP plugin
├── simple-starter-web/       # Web plugin
├── simple-starter-security/  # Security plugin
├── simple-starter-schedule/  # Scheduled job plugin
└── README.md                 # This document (module navigation)
```
