# simple-starter-macro

English | [简体中文](README.zh-CN.md)

> **Experimental status**
>
> - This is a 0.x experimental release; the public API may change in breaking ways.

`simple-starter-macro` provides every **procedural macro** of the simple-starter framework. It expands declarative annotations into the low-level code for component registration, dependency injection, lifecycle callback registration, route mounting and security resource collection.

> **Note**: this crate is a pure procedural macro crate; users **never need to depend on it directly**. The core macros are re-exported by `simple-starter-core`, the AOP macros by `simple-starter-aop`, the scheduled job macros by `simple-starter-schedule`, the Web macros by `simple-starter-web` and the security macros by `simple-starter-security`. A direct dependency is only useful when you write a plugin module that needs macros from several modules at once.

## I. How it works

### 1. Compile-time static collection with inventory

Rust has no runtime reflection. The core idea behind the macros is: **expand each declarative annotation into static registration metadata and let `inventory` collect it at compile time**.

```rust
#[component(name = "userService")]
struct UserService { /* ... */ }
```

expands to (illustrative):

```rust
struct UserService { /* ... */ }

// Build the metadata: dependency list + constructor closure + lifecycle closures
::simple_starter_core::submit! {
    ::simple_starter_core::__private::ComponentProcessorFactory {
        type_id: ::std::any::TypeId::of::<UserService>(),
        dependencies: &[],
        trait_dependencies: &[],
        type_dependencies: &[],
        name: "userService",
        condition: None,
        constructor: || {
            let wrapper = ::simple_starter_core::ComponentWrapper::<UserService>::new(
                /* create_fn: assemble the field injections and construct the instance */,
                /* init_fn: call init_method */,
                /* destroy_fn: call destroy_method */,
            );
            Box::new(wrapper)
        }
    }
}
```

At startup the application walks every component registration collected by inventory and performs registration, condition filtering, topological sort and creation. `type_id` is the declared type produced by the factory (`TypeId::of::<T>()`), used for definition metadata, aspect target matching and install-time consistency validation; once an aspect proxy wraps the component, the runtime instance type may differ from the declared type.

### 2. Referencing the runtime through absolute paths

Expanded code references the runtime and sibling modules through **absolute paths** (`::simple_starter_core::...`, `::simple_starter_aop::...`, `::simple_starter_web::...`, `::simple_starter_security::...`). Independent of the user's `use` imports, the expansion resolves correctly in any namespace.

### 3. Conditional lazy closures

The `condition` parameter accepts an arbitrary expression; the macro wraps it in a lazy closure (`Some(|| expr)`) that is evaluated once at registration time and is not constrained by a static initialization context:

```rust
#[component(condition = simple_starter_core::ComponentCondition::on_missing_trait::<dyn CacheService>())]
pub struct DefaultCacheService;
```

## II. Exported macros in use

### Core macros (re-exported by simple-starter-core)

#### 1. `#[component]` — struct components

Marks a struct as a component and brings it under lifecycle management. Accepted parameters:

| Parameter | Description |
|---|---|
| `name` | Component name (defaults to the short struct name) |
| `init_method` | Name of the initialization method (runs right after injection completes; the topological order guarantees that dependencies finish initialization first). Expected signature `async fn init(&self)`: called with a shared reference while the registry still owns the instance, so it can only read or borrow itself |
| `destroy_method` | Name of the destruction method (called in reverse creation order on exit). Expected signature `async fn destroy(self)`: called with an owned instance, so it can consume fields and move out internal resources |
| `condition` | Registration condition expression (the component is not registered when the condition is not met) |

```rust
#[component(name = "databaseComponent", init_method = "init", destroy_method = "disconnect")]
struct DatabaseComponent {
    url: String,                       // fields without #[inject] / #[value] use Default::default()
    #[inject] cache: Arc<dyn CacheService>,  // injected fields — see #[inject]
    #[value("database.pool_size")] pool_size: u32, // configuration value binding — see #[value]
}

impl DatabaseComponent {
    async fn init(&self) -> anyhow::Result<()> { Ok(()) }
    async fn disconnect(self) -> anyhow::Result<()> { Ok(()) }
}
```

> Note that the two methods receive the component in different forms: `init` is called with a shared `&self` reference (the registry still owns the instance), while `destroy` is called with an owned `self` (the instance has been moved out of the registry, so it can move out internal resources such as returning a connection pool or writing back a file).

#### 2. `#[provider]` — function factories

Registers a function as a component factory, which suits third-party types or objects that need non-trivial initialization. Function parameters are injected from the container automatically unless marked with `#[value("config.path")]` (same rules as `#[inject]` otherwise); both synchronous and asynchronous functions are supported, and the return type may wrap `Result<T, E>` (the outer `Result` is stripped and errors are propagated) or return `T` directly — the component type is the resulting `T`. Accepted parameters:

| Parameter | Description |
|---|---|
| `name` | Component name (defaults to the short type name) |
| `destroy_method` | Destruction logic (function path or closure expression) |
| `condition` | Registration condition expression (the component is not registered when the condition is not met) |
| `primary` | Valueless marker declaring this instance the **primary instance** of the return type (see below) |

```rust
#[provider(destroy_method = db_destroy)]
async fn db_factory(cfg: Arc<DbConfig>) -> Result<DatabaseConnection, DbErr> {
    let db = Database::connect(&cfg.url).await?;
    Ok(db)
}

async fn db_destroy(db: DatabaseConnection) -> anyhow::Result<()> { Ok(()) }
```

**The `primary` marker**: when a type has several instances, declares the one returned first for by-type lookup (`get_component::<T>()`). At most one primary per type. Only `#[provider]` supports it — multiple instances of one type can only come from multiple factory functions; `#[component]` / `#[configuration]` produce exactly one instance per type, so no marker is needed.

```rust
// Two instances of the same type; mainDb is the primary one for by-type lookup
#[provider(name = "mainDb", primary)]
async fn create_main_db() -> anyhow::Result<Database> { /* ... */ }

#[provider(name = "backupDb")]
async fn create_backup_db() -> anyhow::Result<Database> { /* ... */ }

#[component]
struct UserService {
    #[inject] db: Arc<Database>,               // injects mainDb (the primary) preferentially
    #[inject(name = "backupDb")] backup: Arc<Database>, // injected by name
}
```

**Parameter injection**: provider function parameters are **all injected by default** (`#[inject]` is optional and purely declarative) unless marked with `#[value("config.path")]`; both by-type and by-name injection are supported:

| Parameter shape | Behavior |
|---|---|
| `Arc<T>` | inject by concrete type (primary first → short-name fast path → fall back to the unique instance) |
| `Arc<T>` + `#[inject(name = "x")]` | inject precisely by component name |
| `Arc<dyn Trait>` | inject the unique implementation of the trait (an error if several exist) |
| `Arc<dyn Trait>` + `#[inject(name = "x")]` | inject the implementation selected by trait + component name |
| `Vec<Arc<dyn Trait>>` | collect every implementation of the trait (combining it with `#[inject(name = ...)]` is a compile error) |
| `T` + `#[value("config.path")]` | bind directly from the merged TOML configuration (`T: serde::de::DeserializeOwned`, no `Arc` required) |

```rust
#[provider]
async fn report_service(
    cfg: Arc<DbConfig>,                                        // injected by type
    #[inject(name = "backupDb")] backup: Arc<Database>,        // concrete type injected by name
    #[inject(name = "JsonParser")] json: Arc<dyn FileParser>,  // trait implementation injected by name
    all: Vec<Arc<dyn FileParser>>,                             // collect all implementations
    #[value("report.limit")] limit: u32,                       // configuration value binding
) -> anyhow::Result<ReportService> { /* ... */ }
```

#### 3. `#[configuration]` — configuration components

Registers a struct as a configuration component: at startup it is deserialized from the global configuration (TOML) using `prefix`, so the struct must satisfy `serde::de::DeserializeOwned` (typically via `#[derive(serde::Deserialize)]`). Single-argument shorthand: `#[configuration("server.http")]`; the full form also supports `name` and `condition`.

```rust
#[derive(serde::Deserialize)]
#[configuration("database")]
struct DbConfig { url: String }
```

#### 4. `#[inject]` — dependency injection marker

Applies to component fields or provider parameters. Supported forms:

| Form | Meaning |
|---|---|
| `#[inject]` | inject by type (when a primary instance is declared for that type, the primary instance wins) |
| `#[inject("name")]` / `#[inject(name = "name")]` | inject by name |

Together with the type shape: `Arc<T>` (concrete type), `Arc<dyn Trait>` (the unique trait implementation / a name-selected implementation), `Vec<Arc<dyn Trait>>` (all implementations, name selection not allowed).

```rust
#[component]
struct ParserController {
    #[inject] json: Arc<dyn FileParser>,                 // the unique implementation
    #[inject(name = "CsvFileParser")] csv: Arc<dyn FileParser>, // a specific implementation
    #[inject] all: Vec<Arc<dyn FileParser>>,             // all implementations
}
```

#### 5. `#[value]` — configuration value binding

Binds a component field or provider parameter directly to a dot-separated path in the merged TOML configuration, without registering a configuration component first. Environment placeholders (`${VAR}` / `${VAR:default}`) are already expanded when the value is read, and the target type must satisfy `serde::de::DeserializeOwned` (typically via `#[derive(serde::Deserialize)]`). Supported forms: `#[value("config.path")]` and `#[value(path = "config.path")]`. At most one binding attribute (`#[inject]` or `#[value]`) is allowed per target, so combining or repeating them is a compile error; a missing path or type mismatch fails startup with the configuration path in the error.

```rust
#[component]
struct DemoService {
    #[value("env_test.rustrover_path")] rustrover_path: String,
    #[value(path = "web.port")] port: u16,
}
```

#### 6. `#[injectable]` — trait implementation registration

Applies to an `impl Trait for Type` block and registers the trait → implementation mapping: `trait_type_id` + `impl_type_id` + a type-erased accessor (safely downcasts the component instance to the concrete type, performs a forward coercion to `Arc<dyn Trait>`, and boxes it into `Box<dyn Any + Send + Sync>` for caching).

```rust
#[injectable]
impl FileParser for JsonParser {
    fn parse(&self, content: &str) -> anyhow::Result<Vec<String>> { /* ... */ }
}
```

#### 7. `#[lifecycle]` — container-level lifecycle callbacks

Applies to an `impl ComponentLifecycle for Type` block and registers container-level batch callbacks (both methods have an empty default implementation; override as needed):

| Method | Timing |
|---|---|
| `after_all_ready(&self, container)` | after every component has been created + initialized, runs as a batch in forward creation order |
| `before_destroy(&self, container)` | before any component is destroyed, runs as a batch in reverse creation order (the global cache is still populated and all components are alive and mutually resolvable) |

The signature carries an `Arc` reference to the container (matching what `AppContext::container()` returns), so callbacks can deref it to query any component directly; clone explicitly when ownership must be propagated.

```rust
#[lifecycle]
#[async_trait::async_trait]
impl ComponentLifecycle for DatabaseComponent {
    async fn after_all_ready(
        &self,
        container: &Arc<ComponentContainer>,
    ) -> anyhow::Result<()> {
        let cache = container.get_component::<CacheService>()?;
        Ok(())
    }
}
```

#### 8. `#[event_listener]` — event listeners

Applies to an `impl EventListener<E> for Type` block and registers the implementing component as a listener for that event type: the publisher collects it automatically in the container-ready batch (`after_all_ready`) and broadcasts events when they are published (see the event system section of the core README). Listeners are collected by the publisher purely as callback components and **do not take part in trait injection** (no `#[injectable]` required).

```rust
#[component]
struct LoginListener;
#[event_listener]
#[async_trait::async_trait]
impl EventListener<UserLoginEvent> for LoginListener {
    async fn on_event(&self, event: &UserLoginEvent) -> anyhow::Result<()> { Ok(()) }
}
```

### AOP macros (re-exported by simple-starter-aop)

| Macro | Purpose | Details |
|---|---|---|
| `#[aspect]` | Applied to `impl Trait for Type` to generate a method-level aspect proxy; `mode = "typed"` (default) uses `Around`, `mode = "simple"` uses `SimpleAspect`; `advice = [...]` declares global advice | [aop README](../simple-starter-aop/README.md) |
| `#[advise]` | Method-level advice marker; only effective inside the outer `#[aspect]` and adds advice for that method | [aop README](../simple-starter-aop/README.md) |

```rust
use simple_starter_aop::{Around, MethodContext, aspect};

#[component]
pub struct GreeterImpl;

#[aspect(advice = [AuditAspect])]
#[async_trait]
impl Greeter for GreeterImpl {
    #[advise(LogAspect)]
    async fn greet(&self, name: String) -> anyhow::Result<String> {
        Ok(format!("Hello, {name}"))
    }
}
```

### Scheduled job macros (re-exported by simple-starter-schedule)

| Macro | Purpose |
|---|---|
| `#[cron_job]` | scheduled job from a free function: `expr` / `every` / `name` parameters; the trigger may be left empty and supplied by configuration |
| `#[scheduled]` | job declarations on a component `impl` block: methods inside the block marked with `#[cron_job(...)]` become the job bodies |

```rust
use simple_starter_schedule::{cron_job, scheduled};

// Free function form: a parameterless async fn
#[cron_job("*/5 * * * * *")]
async fn heartbeat_task() { tracing::info!("心跳检查"); }

#[cron_job(every = "30s")]
async fn poll_task() { /* ... */ }

// Component method form: the job body is the method itself, and its dependencies are injected into the owning component during assembly
#[component]
pub struct HeartbeatService {
    #[inject]
    repository: std::sync::Arc<Repository>,
}

#[scheduled]
impl HeartbeatService {
    #[cron_job("*/5 * * * * *")]
    async fn tick(&self) { /* ... */ }
}
```

Both forms must be `async`; free functions must not take parameters, and methods take only `&self` and return `()`.
Job bodies never receive trigger arguments — the trigger is decided jointly by the macro default and the configuration.

### Web macros (re-exported by simple-starter-web)

| Macro | Purpose | Details |
|---|---|---|
| `#[get]` / `#[post]` / `#[put]` / `#[delete]` | route registration for free functions (`path` / `state` parameters) | [web README](../simple-starter-web/README.md) |
| `#[rest_controller]` | block-level REST controller on an impl block (base path + batch method registration) | [web README](../simple-starter-web/README.md) |
| `#[get_mapping]` / `#[post_mapping]` / `#[put_mapping]` / `#[delete_mapping]` | route markers on controller methods | [web README](../simple-starter-web/README.md) |
| `#[json_response]` | wraps a handler's return value into `axum::Json<T>` automatically | [web README](../simple-starter-web/README.md) |

### Security macros (re-exported by simple-starter-security)

| Macro | Purpose | Details |
|---|---|---|
| `#[security]` | security resource registration for free functions (used with the route macros) | [security README](../simple-starter-security/README.md) |
| `#[security_controller]` | marks an impl block as a security module (used with `#[rest_controller]`) | [security README](../simple-starter-security/README.md) |
| `#[security_resource]` | method-level resource marker (resources are registered only when marked explicitly) | [security README](../simple-starter-security/README.md) |

## III. Combined usage example

The following example chains several macros into a single controller:

```rust
use simple_starter_core::{component, inject};
use simple_starter_security::{security_controller, security_resource};
use simple_starter_web::{post_mapping, rest_controller, json_response_wrap, JsonResponse};
use simple_starter_web::axum::extract;
use std::sync::Arc;

#[component]
pub struct StudentController {
    #[inject]
    student_service: Arc<StudentService>,
}

#[security_controller]
#[rest_controller("/student")]
impl StudentController {
    #[post_mapping("/add")]
    #[security_resource]
    pub async fn add_student(
        &self,
        extract::Json(student): extract::Json<StudentDto>,
    ) -> JsonResponse {
        json_response_wrap!(function_name = "添加学生", {
            self.student_service.add(student).await?;
            Ok(())
        })
    }
}
```

After expansion: `StudentController` is registered as a component and gets `StudentService` injected; `#[rest_controller]` generates an Axum route handler for each method and registers a route through the hidden `__private::RouteFactory`; `#[security_controller]` + `#[security_resource]` register `ResourceEntry` security resources.
