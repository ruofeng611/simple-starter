# simple-starter-core

English | [简体中文](README.zh-CN.md)

> **Experimental status**
>
> - This is a 0.x experimental release; the public API may change in breaking ways.

`simple-starter-core` is the **runtime core** of the simple-starter framework: it provides configuration management, the component model, assembly-phase definition transformation, dependency injection, the plugin system, the event system and lifecycle management. Plugins such as web / security and user applications are all built on top of it.

## I. Basic Principles

### 1. Component model

A component is the smallest unit the framework manages. Every component goes through the full lifecycle:

1. **Registration**: the `#[component]` / `#[provider]` / `#[configuration]` macros emit static registration metadata at compile time, which `inventory` collects automatically (Rust has no reflection, so collection happens statically at compile time).
2. **Conditional filtering**: every `condition` expression is evaluated during registration; anything that does not match takes no part in assembly.
3. **Dependency ordering**: a directed graph is built from the three kinds of dependency a component can declare (name / trait / type), and Kahn's topological sort yields the creation order; if a dependency cycle exists the sorted result is shorter than the component count, so the framework reports an error together with the cycle path.
4. **Creation**: constructors are invoked in dependency order; fields without an explicit `#[inject]` / `#[value]` binding are filled with `Default::default()`.
5. **Initialization**: `init_method` runs **immediately** after each component has been created (it runs as soon as injection is complete, the counterpart of Spring's `@PostConstruct`; topological order guarantees that dependency components have already finished create + init, so `init` can safely access all of them). Method signature `async fn init(&self)`: it is called through a shared `Arc<T>` reference, ownership of the instance still lives in the container, and the method can only read/borrow itself.
6. **Container-ready batch (optional)**: once all components have been created + initialized, `ComponentLifecycle::after_all_ready` runs as a batch in creation order (the counterpart of Spring's `SmartInitializingSingleton`).
7. **Pre-destruction batch (optional)**: on exit, `ComponentLifecycle::before_destroy` runs first as a batch in reverse creation order (at this point the global caches are not cleared yet and every component is alive, so they can still resolve each other), and only then does per-component destruction begin.
8. **Destruction**: `destroy_method` is executed in reverse creation order. Method signature `async fn destroy(self)`: unlike init, it is called with an owning instance `T` whose ownership has been moved out of the container, so it can consume fields and take out internal resources. Destruction requires that nothing else holds the instance (`Arc` count of 1), and the check is enforced whether or not the component implements `destroy_method`: a leaked reference (count > 1) is surfaced as an error instead of being silently left unreleased.

### 2. Dependency injection

Injection targets come in three shapes for container injection, and the way a dependency is declared determines the injection strategy; `#[value]` bypasses the container and reads a configuration path directly:

| Field/parameter shape | Injection semantics | Dependency declaration |
|---|---|---|
| `Arc<T>` (no name) | Injected by concrete type (primary first → single-instance fast path → short-name fast path → ambiguous/not-found fallback; custom names still match) | TypeId of the type |
| `Arc<T>` (named) | Injected by exact component name | Component name |
| `Arc<dyn Trait>` (no name) | Injected as the unique implementation of the trait (multiple implementations are an error) | TypeId of the trait |
| `Arc<dyn Trait>` (named) | Injected as the given implementation via trait + name | Component name |
| `Vec<Arc<dyn Trait>>` | Collects every implementation of the trait (cannot be by name) | TypeId of the trait |
| `T` + `#[value("config.path")]` | Binds the merged configuration value directly (not container injection; `T: serde::de::DeserializeOwned`) | None |

### 3. Trait object injection and safe type erasure

Injecting `Arc<dyn Trait>` requires caching the component instance as a trait object so that it can be queried by trait at runtime. The framework does this entirely with safe code:

1. **Write side**: the `#[injectable]` macro generates an accessor that safely downcasts the component instance (`Arc<dyn Any + Send + Sync>`) to the concrete type `Arc<ConcreteType>`, then performs a forward coercion to `Arc<dyn Trait>` (the compiler generates the complete trait object metadata and keeps it inside the fat pointer). The resulting Sized value `Arc<dyn Trait>` is then boxed into `Box<dyn Any + Send + Sync>` for type erasure and stored in `trait_obj_cache` under a two-level index `TypeId::of::<dyn Trait>() → instance name`.
2. **Read side**: during injection the cached `Box<dyn Any + Send + Sync>` is looked up, `downcast_ref::<Arc<Trait>>()` (an ordinary `Any` downcast to the concrete Sized type `Arc<dyn Trait>`) is cloned, and the `Arc<dyn Trait>` is returned.

The whole path neither disassembles nor reassembles fat pointers, relies on no vtable layout assumption, and contains no `unsafe` code.

Combined with direct `TypeId` matching (trait dependencies produce `TypeId::of::<dyn Trait>()` during macro expansion, evaluated at compile time as a const fn), there is no string bridging anywhere along the way, and traits with the same name in different crates never collide.

### 4. Plugin system

A plugin is a framework-level extension unit. Plugins run a three-phase lifecycle in topological order (`dependencies()` declares dependencies) and are strictly interleaved with component loading:

```
plugin sorting → assemble (assembly phase) → component loading → components_ready (component-ready phase) → finalize (finalization phase) → startup hooks
```

| Phase | Timing | Responsibility |
|---|---|---|
| `assemble` | Before component loading | Puts the extension registry into extension storage (`Extensions`, the only collaboration surface in this phase) so other plugins can register extensions; definition transformers are registered here as well |
| `components_ready` | After every component has been created + initialized | Fetches collaboration-interface instances from the component container and builds plugin collaboration structures (e.g. middleware state) |
| `finalize` | After all plugins are ready | Consumes the extension registry, builds and starts services |

### 5. Configuration layering

Configuration is merged from lowest to highest priority: **hard-coded defaults → plugin default configuration → user-code default configuration → application.toml → application-{profile}.toml**. The merged global configuration is held by `AppContext` (`AppContext::config()`) and distributed through plugin components_ready / finalize, the startup/shutdown hooks and the create callbacks (configuration components and `#[value]` bindings); read a value by dot-separated path with `get_config_value_by_path(&config, "a.b.c")`, or deserialize a section into a struct with `get_config_to_struct::<T>(&config, "prefix")`.

Three framework-level environment variables customize startup: `SIMPLE_STARTER_PROFILE` selects the active profile (taking precedence over `[app].profile`); `SIMPLE_STARTER_CONFIG_DIR` adds the highest-priority directory searched for `application.toml` and profile files; `SIMPLE_STARTER_LOG_FILTER` overrides the tracing filter directives (invalid directives are ignored; when unset, empty or yielding no valid directive it falls back to `[logger].level`).

String values in the merged configuration may reference environment variables through placeholders, which is intended mainly for secrets that should not be committed to TOML files:

```toml
[database]
password = "${DB_PASSWORD}"
dsn = "${DATABASE_DSN:sqlite:///tmp/default.db}"
literal = "$${NOT_A_PLACEHOLDER}"
```

- `${VAR}` is required: startup fails when `VAR` is unset or not valid Unicode.
- `${VAR:default}` uses `default` when `VAR` is unset; a variable explicitly set to an empty string is kept as empty. The default value starts after the first `:`.
- `$${` escapes a literal `${`; any other `$` is left untouched.
- Placeholders are expanded once on the final merged tree, after defaults, `application.toml` and the profile file have been merged. A placeholder in a lower layer that is overridden by a higher layer is never resolved and cannot fail startup.
- Only TOML string values (including strings inside arrays) are expanded, and substituted values are not re-scanned. No type coercion is performed; keep numeric or boolean settings as plain TOML values.
- Resolution receipts are logged after tracing is initialized with the configuration path and variable name only, never the resolved value.

### 6. Conditional registration

`#[component(condition = ...)]` / `#[provider(condition = ...)]` support evaluation at registration time: components whose condition does not hold step aside automatically. This is the core mechanism behind "a plugin provides the default implementation and the user overrides it"; see `ComponentCondition` below.

### 7. Definition transformation (assembly-phase component generation)

Component definitions are not frozen after `inventory` collection. `Application` pre-installs an empty `DefinitionTransformerRegistry` into `Extensions` before plugins assemble, plugins register their `DefinitionTransformer`s in `assemble`, and the registry is taken out of `Extensions` before loading, so the registration window closes when assembly ends. The loading order is:

```text
inventory collection → transformer application (stable sort by `order`) → name uniqueness check +
install → condition filtering → index building → topological create + init
```

A transformer receives the mutable `DefinitionSet` and the merged global configuration. Each `ComponentDefinition` carries a name, the declared type (`component_type_id`; build with `ComponentDefinition::new::<T>` or `new_with_type_id`), name/trait/type dependencies, an optional condition and a constructor factory (`Arc<dyn Fn() -> Box<dyn ComponentProcessor>>`, so generated definitions can capture per-instance data). Typical uses:

- generate one component (or a component group) per configuration entry, e.g. one pool/repo pair per datasource;
- remove definitions that `ComponentCondition` cannot express (foreign definitions from other crates, config-shape rules, batch removal);
- remove and re-add a definition under the same name to swap its implementation while consumers keep their injection points (mock / override scenarios).

Duplicate names are rejected at install; dynamically generated definitions cannot declare a `primary` instance; a generated component participates in trait injection only when its concrete type has an `#[injectable]` impl. Removing a definition that others depend on by name fails the graph build, so prefer same-name replacement. See the `multi-datasource` plugin in `test-practice` for a complete example.

### 8. Method-level AOP

Method-level AOP is provided by the separate `simple-starter-aop` crate (see [its README](../simple-starter-aop/README.md)); core only keeps the generic definition-transformation and component-metadata extension points it builds on.

## II. Exported User-Facing Components and API

### 1. Application (the application builder)

`Application` is the application entry point: it is built with a fluent chain and started by `run()`:

```rust
fn main() {
    Application::new()
        .register_plugin(MyPlugin::new())        // register a plugin (can be called repeatedly)
        .add_default_config(toml! { /* ... */ }) // in-code default configuration
        .add_startup_hook(|ctx| async move {     // startup hook (receives &mut AppContext)
            let db = ctx.container().get_component::<Database>()?;
            Ok(())
        })
        .add_shutdown_hook(|ctx| async move { Ok(()) }) // shutdown hook (receives &mut AppContext)
        .run();
}
```

| Method | Description |
|---|---|
| `new()` | Creates an instance |
| `register_plugin(p)` | Registers a plugin (dependencies are topologically sorted automatically) |
| `add_default_config(v)` | Adds in-code default configuration (higher priority than plugin defaults, lower than configuration files) |
| `add_startup_hook(f)` / `add_shutdown_hook(f)` | Startup/shutdown hooks (async closures receiving `&mut AppContext`, which can query components, read configuration and register background tasks) |
| `set_tokio_runtime_factory(f)` | Custom Tokio runtime factory |
| `add_log_layer_factory(l)` | Appends a custom tracing layer |
| `set_main_loop_hook(f)` | Custom main loop (a GUI framework takes over the main thread and receives the Application by value; once the main loop returns, dropping the Application runs the shutdown sequence automatically — if the main loop never returns, call `drop(application)` manually before the process exits) |
| `context()` / `context_mut()` | Obtains the application context `AppContext` (configuration, component container, extension storage, background task registrar) |
| `get_runtime_as_ref()` / `get_runtime_as_mut()` | Obtains a reference to the Tokio runtime (day-to-day use goes through `handle().clone()` to spawn across threads) |
| `try_run()` | Starts the application (blocking) and returns `anyhow::Result<()>`; startup errors are returned instead of swallowed, which suits CLI exit codes and integration tests asserting startup failures |
| `run()` | Starts the application (blocking); a wrapper around `try_run()` that prints `FATAL` errors to stderr on failure |

> The shutdown sequence runs automatically from `Drop` (cancel tasks → shutdown hooks → plugins shut down in reverse order → components destroyed in reverse order); the user never has to invoke it explicitly.
> If the host process terminates without running destructors (e.g. a GUI framework exiting through `std::process::exit`), `Drop` never fires, so call `drop(application)` manually before the process exits to guarantee that the shutdown sequence executes.
> Note: `Application` must not be dropped inside a Tokio runtime context (a `block_on` constraint).

### 2. Application context and configuration (runtime access utilities)

Component lookup and configuration reads all go through `AppContext` (`Application::context()` / the `&mut AppContext` parameter of plugins and hooks):

| API | Description |
|---|---|
| `AppContext::config()` / `container()` | Global configuration (`Arc<Value>`) / component container (`Arc<ComponentContainer>`) |
| `get_config_value_by_path(&config, "a.b")` | Reads a configuration value by dot-separated path |
| `get_config_to_struct::<T>(&config, "prefix")` | Deserializes the configuration under a prefix into a struct |
| `insert_extension(v)` / `get_extension::<T>()` / `get_extension_mut::<T>()` / `remove_extension::<T>()` | Extension context (an AnyMap) for passing collaboration data between plugins |
| `add_task_spawn_factory_in_context(f)` | Registers an async background task (receives a CancellationToken and exits gracefully) |
| `get_component::<T>()` | Fetches a component by type (primary first → single-instance fast path → short-name fast path → ambiguous/not-found fallback) |
| `get_component_by_type::<T>()` | Returns all instances of the type (empty when none; uses the per-type index) |
| `get_component_by_name::<T>("name")` | Fetches a component by name |
| `get_component_by_trait::<dyn Trait>()` | Fetches the unique implementation of a trait |
| `get_component_by_trait_and_name::<dyn Trait>("name")` | Fetches the given implementation via trait + name |
| `get_components_by_trait::<dyn Trait>()` | Collects every implementation of the trait as `Vec<Arc<dyn Trait>>` |
| `app_container()` / `app_config()` | Reads the global context snapshots (read-only access points for scenarios without context propagation; requires `[app] enable_global_snapshot = true`, see below) |

#### Global context snapshots (read points for scenarios without context propagation)

`app_container()` / `app_config()` mirror the component container and the global configuration of `AppContext` into global static snapshots (both installation and reads are `Arc` clones and never transfer ownership) for **scenarios without context propagation** to read: background threads the user creates itself, utility functions that cannot receive injections, and so on. The typical use is the `state` expression of a route macro (routes are built during plugin finalize, later than the installation of the container snapshot):

```rust
#[get(
    path = "/student/{id}",
    state = simple_starter_core::app_container()
        .expect("global container snapshot must be installed before route registration")
        .get_component::<StudentService>()
        .expect("StudentService component must be registered")
)]
```

- **Switch**: **not installed** by default — snapshots are installed only when `[app] enable_global_snapshot = true`; while disabled both entry points always return `None` (the framework itself does not use the snapshots, so disabling them does not affect framework operation)
- **Installation receipts**: when enabled, the startup log prints `Global config snapshot installed: [app_config]` (after configuration loading) and `Global container snapshot installed: [app_container]` (after component assembly) respectively
- **Installation**: the two snapshots are installed independently — the configuration snapshot right after configuration loading (at the start of `Application::run`), the component container snapshot after the `after_all_ready` batch (callbacks inside that batch reach the container through hook parameters and do not rely on the global snapshot)
- **Clearing**: the component container snapshot is cleared before the `before_destroy` batch (which likewise uses hook parameters); the configuration snapshot is cleared after component destruction, as the last step of the shutdown sequence
- **Valid window**: `app_container` is readable only during the run period (after the `after_all_ready` batch, up to before the `before_destroy` batch) and returns `None` outside it; `app_config` is readable from the end of configuration loading all the way to the end of component destruction. Reads outside the window return `None`; a reader that already holds an `Arc` clone sees a hollowed-out shell (lookups fail safely and nothing dangles). Note: the snapshot windows constrain only the snapshot entry points themselves — the safe window for container queries is wider (it opens as soon as the container is frozen, see section VI), and the moments when the framework hands out a container reference (hook parameters, `AppContext::container()`) are not limited by the snapshot windows
- **Single-instance constraint**: the static slots are globally unique per process, so starting several `Application`s in sequence in the same process panics on the second installation (fail-fast)
- **Positioning**: this is an escape hatch beside dependency injection, not a replacement for the injection mechanism — code that can obtain the context through field injection / hook parameters should prefer injection

### 3. Core macros (re-exported by this module, no need to depend on the macro crate)

| Macro | Purpose |
|---|---|
| `#[component]` | Marks a struct as a component: `name` / `init_method` / `destroy_method` / `condition` |
| `#[provider]` | Marks a function as a component factory: `name` / `destroy_method` / `condition` / `primary` |
| `#[configuration]` | Marks a struct as a configuration component, deserialized from the global configuration |
| `#[inject]` | Marks a field/parameter as an injected dependency |
| `#[value]` | Binds a field/parameter directly to a dot-separated configuration path (`#[value("config.path")]`) |
| `#[injectable]` | Marks a trait implementation, registering the trait → implementation mapping |
| `#[lifecycle]` | Marks a `ComponentLifecycle` implementation, registering container-level periodic callbacks (`after_all_ready` / `before_destroy`) |
| `#[event_listener]` | Declarative event listener |

```rust
use simple_starter_core::{component, configuration, injectable, provider};

// configuration component: deserialized from the [database] section of the TOML
#[derive(serde::Deserialize)]
#[configuration("database")]
struct DbConfig { url: String }

// function factory: for a third-party type such as DatabaseConnection; parameters are injected automatically by type
#[provider]
async fn db_factory(cfg: std::sync::Arc<DbConfig>) -> anyhow::Result<DatabaseConnection> {
    Database::connect(&cfg.url).await
}

// multiple instances + primary: mainDb is the primary instance when fetching by type
#[provider(name = "mainDb", primary)]
async fn main_db() -> anyhow::Result<DatabaseConnection> { /* ... */ }

// struct component: fields have their dependencies injected, and init_method runs immediately after injection
#[component(init_method = "init")]
struct UserService {
    #[inject]
    db: std::sync::Arc<DatabaseConnection>,
    #[value("database.pool_size")]
    pool_size: u32,
}
impl UserService {
    async fn init(&self) -> anyhow::Result<()> { Ok(()) }
}

// container-level periodic callbacks (optional): batch callbacks after all components are ready /
// before all components are destroyed. Both methods have empty default implementations; override as
// needed. The signature takes a container Arc reference (the same shape AppContext::container()
// returns) — deref to query directly, and clone explicitly when ownership must be propagated
#[lifecycle]
#[async_trait::async_trait]
impl simple_starter_core::ComponentLifecycle for UserService {
    async fn after_all_ready(&self, container: &std::sync::Arc<simple_starter_core::ComponentContainer>) -> anyhow::Result<()> {
        let _ = container;
        Ok(())
    }
}
```

### 4. Plugin trait (custom plugins)

```rust
#[async_trait::async_trait]
impl Plugin for MyPlugin {
    fn name(&self) -> &'static str { "MyPlugin" }
    fn dependencies(&self) -> &[&'static str] { &["WebPlugin"] }  // optional: declare dependencies
    fn default_config(&self) -> toml::Value { /* optional: plugin default configuration */ }

    // assembly phase: only extension storage is granted; no component exists yet, and configuration
    // and the task factory are not visible
    async fn assemble(&mut self, extensions: &mut simple_starter_core::Extensions) -> anyhow::Result<()> { Ok(()) }
    async fn components_ready(&mut self, ctx: &mut simple_starter_core::AppContext) -> anyhow::Result<()> { Ok(()) }
    async fn finalize(&mut self, ctx: &mut simple_starter_core::AppContext) -> anyhow::Result<()> { Ok(()) }
}
```

### 5. Injectable trait (the supertrait of injectable traits)

Every **injectable trait** must extend `Injectable` (a blanket impl for `Any + Send + Sync`), so that the trait and its `dyn` form satisfy the `Any + Send + Sync + 'static` bounds: this allows `Arc<dyn Trait>` to be boxed as a Sized value into the type-erased cache and safely recovered on lookup:

```rust
use simple_starter_core::Injectable;

pub trait FileParser: Injectable {
    fn parse(&self, content: &str) -> anyhow::Result<Vec<String>>;
}
```

> Only traits that take part in injection need this bound. Container-level periodic callbacks (`ComponentLifecycle`) and event listeners (`EventListener`) do not take part in trait injection; they use `Any + Send + Sync` directly as their supertrait and do not extend `Injectable`.

### 6. ComponentCondition (conditional registration)

| Condition | Semantics |
|---|---|
| `on_missing_type::<T>()` | No other registered component has the concrete type `T` (default implementation + user override) |
| `on_missing_trait::<dyn Trait>()` | No other registered component implements the trait (the trait replaces the default implementation) |
| `on_property("a.b")` | The global configuration contains that dot-separated path key |
| `on_property_eq("a.b", "v")` | The string value of that key in the global configuration equals `v` |
| `Custom(fn(&ConditionContext) -> bool)` | User-defined condition |

```rust
// default implementation: registered only when the user provides no CacheService implementation
#[component(condition = simple_starter_core::ComponentCondition::on_missing_trait::<dyn CacheService>())]
pub struct DefaultCacheService;
```

### 7. Event system (Spring-style publish/listen)

```rust
use simple_starter_core::{event_listener, inject, AppEvent, EventPublisherExt, component};

// 1. define the event: implement the AppEvent marker trait
#[derive(Debug)]
struct UserLoginEvent { user_id: String }

// 2. define the listener: an impl block + #[event_listener]; collected automatically with component registration
#[component]
struct LoginListener;
#[event_listener]
#[async_trait::async_trait]
impl EventListener<UserLoginEvent> for LoginListener {
    async fn on_event(&self, event: &UserLoginEvent) -> anyhow::Result<()> { Ok(()) }
}

// 3. publish: inject EventPublisher and call publish_event
#[component]
struct LoginService {
    #[inject]
    publisher: std::sync::Arc<dyn EventPublisher>,
}
impl LoginService {
    async fn login(&self) -> anyhow::Result<()> {
        self.publisher.publish_event(&UserLoginEvent { user_id: "1".into() }).await
    }
}
```

- `AppEvent`: the event marker trait (blanket impl)
- `EventListener<E>`: the listener trait; `#[event_listener]` on the impl block performs the registration. Listeners are only collected by the publisher as callback components and **do not take part in trait injection** (they do not extend `Injectable`)
- `EventPublisher`: the publisher trait; the framework provides a default implementation (registered with the `on_missing_trait` condition, so it steps aside as soon as the user registers their own `EventPublisher` implementation); `EventPublisherExt::publish_event` is a convenience method
- Dispatch: listeners are bucketed by the event's concrete `type_id`; a failing listener is only logged and does not interrupt the broadcast
- Lifecycle alignment: the listener index is collected into a strong-reference snapshot during the container-ready batch (`after_all_ready`) and frozen (lock-free dispatch during the run period); it is cleared in the pre-destruction batch (`before_destroy`). Strong references remove the upgrade cost during dispatch, and clearing in `before_destroy` breaks reference cycles: listeners commonly inject `Arc<dyn EventPublisher>` (a strong reference to the publisher), so if the publisher also holds strong references to listeners the two hold each other in a cycle, no component can ever be released, and the `Arc` count cannot reach 1 at destruction, which fails. Only after the index is cleared and the listeners' strong references are dropped can each component's `Arc` count reach 1 in the destruction loop

### 8. Definition transformation types

The types below back the assembly-phase transformation described in I.7:

| Type | Role |
|---|---|
| `ComponentDefinition` | One component definition: `name`, `component_type_id`, `dependencies` (names), `trait_dependencies`, `type_dependencies`, `condition`, `constructor: ComponentConstructor`; `new::<T>` builds a definition for a concrete type and `new_with_type_id` takes an explicit declared type |
| `DefinitionSet` | Mutable definition collection handed to transformers: `add` / `remove` / `get` / `get_mut` / `iter` / `len` |
| `DefinitionTransformer` | `name()` + `order()` + `apply(&mut DefinitionSet, &Value)`; transformers apply in ascending `order` (stable sort) |
| `DefinitionTransformerRegistry` | Collected in `Extensions` during `assemble`; `register` rejects duplicate transformer names |
| `ComponentProcessor` | Processor contract: `type_id()` is the runtime instance type; a wrapping processor reports the declared original type and instance through `declared_type_id()` / `get_declared_inner_arc_any()` (defaulting to `type_id()` / `get_inner_arc_any()`), which install validation, declared-type lifecycle callbacks and condition snapshots rely on |

```rust
extensions
    .get_mut::<DefinitionTransformerRegistry>()
    .expect("pre-installed by core before assemble")
    .register(Box::new(MyTransformer))?;
```

## III. Combined Usage Example

The following example ties together configuration, components, trait injection and a startup hook:

```rust
use simple_starter_core::{anyhow, component, configuration, inject, injectable, provider};
use simple_starter_core::Application;
use std::sync::Arc;

// 1. configuration component
#[derive(serde::Deserialize)]
#[configuration("database")]
struct DbConfig { url: String }

// 2. a trait with multiple implementations (the plugin defines the interface, the user provides implementations)
trait FileParser: simple_starter_core::Injectable {
    fn parse(&self, content: &str) -> anyhow::Result<Vec<String>>;
}

#[component]
struct JsonParser;
#[injectable]
impl FileParser for JsonParser {
    fn parse(&self, content: &str) -> anyhow::Result<Vec<String>> { Ok(vec![content.into()]) }
}

// 3. function factory (third-party type) + automatic parameter injection
#[provider]
async fn db_factory(cfg: Arc<DbConfig>) -> anyhow::Result<Database> {
    Database::connect(&cfg.url).await
}

// 4. business component: injects a concrete type + every implementation of a trait
#[component(init_method = "init")]
struct ParserService {
    #[inject]
    db: Arc<Database>,
    #[inject]
    parsers: Vec<Arc<dyn FileParser>>,
}
impl ParserService {
    async fn init(&self) -> anyhow::Result<()> { Ok(()) }
}

fn main() {
    Application::new()
        .add_default_config(toml::toml! {
            [database]
            url = "sqlite://./data.db"
        })
        .add_startup_hook(|ctx| async move {
            let db = ctx.container().get_component::<Database>()?;
            tracing::info!("database ready: {:?}", db);
            Ok(())
        })
        .run();
}
```

## IV. Extension Points

| Extension point | Mechanism | How to use |
|---|---|---|
| **Plugin trait** | Three-phase plugin lifecycle + topological sort | Implement `Plugin` and register it with `register_plugin`; declare plugin dependencies in `dependencies()` |
| **Extension context (Extensions)** | AnyMap-style typed key/value storage | Access it directly through the `assemble` parameter during assembly; in the other phases use `AppContext::insert_extension` / `get_extension_mut` to pass collaboration registries between plugins |
| **Component extension (trait object injection)** | `Injectable` + `#[injectable]` + conditional registration | Define a trait interface (extending `Injectable`), have the plugin provide a default implementation (registered with `on_missing_trait`), and a user implementation registered by the user overrides it automatically |
| **Conditional registration** | `ComponentCondition::Custom` | A custom `fn(&ConditionContext) -> bool`, evaluated at registration time |
| **Definition transformation (assembly-phase components)** | `DefinitionTransformer` + `DefinitionTransformerRegistry` (pre-installed by core in `Extensions`) | Register transformers in `assemble`; generate / remove / replace `ComponentDefinition`s from configuration before creation |
| **Event system** | `AppEvent` + `#[event_listener]` + `EventPublisher` | Define the event type, implement listener components, inject the publisher; registering your own `EventPublisher` implementation automatically replaces the default one |
| **Tokio runtime** | `set_tokio_runtime_factory` | Customize runtime construction (e.g. set global thread-pool parameters) |
| **Log layers** | `add_log_layer_factory` | Append a custom tracing layer (e.g. OpenTelemetry export) |
| **Background tasks** | `AppContext::add_task_spawn_factory_in_context` | Register async tasks that live as long as the application from plugin components_ready / finalize and startup hooks; they receive a `CancellationToken` and exit gracefully |
| **Main loop takeover** | `set_main_loop_hook` | GUI-style scenarios take over the main thread while the framework dispatches its core task in the background; when the main loop returns, dropping the Application shuts down automatically — if the main loop never returns, call `drop(application)` manually before the process exits |

### Typical extension scenario: defining an overridable plugin interface

```rust
// plugin side: define the interface + a default implementation (conditionally registered)
pub trait CacheService: simple_starter_core::Injectable {
    async fn get(&self, key: &str) -> Option<String>;
}

#[component(condition = simple_starter_core::ComponentCondition::on_missing_trait::<dyn CacheService>())]
pub struct InMemoryCacheService;
#[injectable]
#[async_trait::async_trait]
impl CacheService for InMemoryCacheService {
    async fn get(&self, key: &str) -> Option<String> { None }
}

// user side: register your own implementation and the default implementation steps aside
#[component]
pub struct RedisCacheService;
#[injectable]
#[async_trait::async_trait]
impl CacheService for RedisCacheService {
    async fn get(&self, key: &str) -> Option<String> { redis::get(key).await }
}
```

## V. Startup Flow Diagram

```mermaid
graph TD
    Start(["Application::run"]) --> ConfigLoad

    subgraph S_Config ["1. configuration and logging setup"]
        ConfigLoad[Load global configuration] --> LoadBase["load application.toml"]
        LoadBase --> CheckProfile{Profile present?}
        CheckProfile -- Yes --> LoadProfile["load application-{profile}.toml"]
        LoadProfile --> MergeConfig["merge configuration: defaults + base + profile"]
        CheckProfile -- No --> MergeConfig
        MergeConfig --> ExpandPlaceholders["expand environment placeholders in string values"]
        ExpandPlaceholders --> InstallConfigSnapshot["install configuration snapshot app_config"]
        InstallConfigSnapshot --> InitTracing[Initialize the Tracing logging system]
        InitTracing --> SetupLayers[Set log layers & file guards]
    end

    subgraph S_Runtime ["2. runtime initialization"]
        SetupLayers --> InitRuntime[Initialize the Tokio runtime]
        InitRuntime --> CheckFactory{Custom factory?}
        CheckFactory -- Yes --> UseFactory[Use the custom runtime factory]
        CheckFactory -- No --> BuildRuntime[Build a multi-threaded/single-threaded runtime]
    end

    subgraph S_Start ["3. startup phase"]
        UseFactory --> CallStart["call self.start()"]
        BuildRuntime --> CallStart
        CallStart --> PluginSort[Sort plugins by dependency]
        PluginSort --> PluginAssemble["loop: plugin.assemble() assembly phase"]
        PluginAssemble --> CheckComps{Any components?}

        subgraph S_Components ["component loading flow"]
            CheckComps -- Yes --> CompLoad[Collect component definitions]
            CompLoad --> CompTransform[Apply definition transformers]
            CompTransform --> CompReg[Register and check name uniqueness]
            CompReg --> CompCond[Evaluate conditions and filter]
            CompCond --> CompTopo[Compute the dependency topological order]
            CompTopo --> CompCycle{Cyclic dependency detected?}
            CompCycle -- Yes --> Error[Return an error]
            CompCycle -- No --> CompCreate["loop: create + init (initialize immediately after creation)"]
            CompCreate --> AfterAllReady["freeze the container (query window opens) + after_all_ready batch"]
        end

        CheckComps -- No --> PluginCompReady
        AfterAllReady --> InstallContainerSnapshot["install container snapshot app_container"]
        InstallContainerSnapshot --> PluginCompReady["loop: plugin.components_ready() component-ready phase"]
        PluginCompReady --> PluginFinalize["loop: plugin.finalize() finalization phase"]
        PluginFinalize --> StartHooks[Run startup hooks]
    end

    subgraph S_Execution ["4. main run loop (safe window for container queries)"]
        StartHooks --> CheckMainLoop{Custom main loop?}
        CheckMainLoop -- "Yes (e.g. GUI)" --> SpawnCore["dispatch the App core management task in the background"]
        SpawnCore --> UserLoop[Run the user-defined main loop hook]
        UserLoop --> UserDrop["main loop ends, Application drops"]
        CheckMainLoop -- "No (default)" --> BlockCore["block waiting for the App core task"]

        subgraph S_CoreTask ["core task logic"]
            BlockCore --> TaskSpawn["spawn registered background tasks"]
            TaskSpawn --> WaitSignal[Wait for an exit signal Ctrl+C / SIGTERM]
        end

        WaitSignal --> AutoShutdown[Trigger the automatic shutdown sequence]
    end

    subgraph S_Shutdown ["5. shutdown sequence"]
        UserDrop --> ShutdownStart["run shutdown()"]
        AutoShutdown --> ShutdownStart
        ShutdownStart --> CancelToken[Cancel the async task token]
        CancelToken --> WaitCore[Wait for the core task to finish]
        WaitCore --> DownHooks[Run shutdown hooks]
        DownHooks --> PluginDown["shut down plugins (reverse order)"]
        PluginDown --> ClearContainerSnapshot["clear the container snapshot app_container"]
        ClearContainerSnapshot --> BeforeDestroy["container-level before_destroy batch"]
        BeforeDestroy --> CompDown["destroy components (reverse order)"]
        CompDown --> ClearConfigSnapshot["clear the configuration snapshot app_config (last step)"]
        ClearConfigSnapshot --> End([process exits])
    end

    style Start fill:#f9f,stroke:#333,stroke-width:2px
    style End fill:#f9f,stroke:#333,stroke-width:2px
    style Error fill:#f00,stroke:#333,color:#fff
    style S_Config fill:#e1f5fe,stroke:#01579b
    style S_Components fill:#fff3e0,stroke:#e65100
    style S_Shutdown fill:#ffebee,stroke:#b71c1c
```

## VI. Concurrency Safety and Usage Windows (UB Constraints)

The framework achieves lock-free reads through lock-free snapshots (`FreezeCell`): writes are confined to the assembly/destruction windows (**single-task serial** — the startup/destruction sequence is one top-level `block_on` future pinned to the calling thread and never work-stolen; even if it were migrated across threads in the future, operations before and after an await inside the same task have a happens-before relationship, so there is still no contention), and reads are confined to the safe query window that opens once the container is frozen (concurrent multi-threaded read-only access). The following constrains two classes of undefined behavior (UB) and states the safe window for each consumer.

> **What these windows mean**: the safe window in this section is the window for **obtaining components through the container** (queries), **not** the safe-access window of the component instance itself — instances are kept alive by `Arc`: once you hold an `Arc<T>`, read-only access to the instance data is not limited by the window (a holder may read at any time); for instances still held during destruction, the framework backs off to a reference-count check that reports an error instead of releasing the instance, so instance access is always safe (the cost is an error/leak, not UB).
>
> **Entry points by category**: every moment at which the framework hands out a container reference (the hook parameter `&Arc<ComponentContainer>`, `AppContext::container()`) lies inside the safe query window — **a reference in hand means queries are safe, with no extra window check needed**; the only entry point that requires you to judge the window yourself is the global snapshot entry point, for which the framework gives no timing guarantee (`app_container()`, an open interval).

### 1. UB surfaces and defenses

**Surface A: concurrent reads/writes outside the window (rejected at runtime + contract as the backstop)** — protection between the snapshot write side (written during assembly, reclaimed during destruction) and the read side (reads from any thread):

**Assembly phase (the UB surface is already eliminated)**:

- Concurrent external reads are rejected at runtime by the poll-section guard: in the BUILDING state only the assembly task itself can read (every external execution flow, including same-thread scheduled tasks spawned by the assembly task, gets `None` and never touches the data); the write side is invisible outside core (`pub(crate)`);
- The assembly task itself alternates reads and writes: create/init use the temporarily remove pattern (take ownership of the processor first, release the mutable borrow of the registry, let callbacks do read-only queries during the await, then put it back) — the write-side borrow never crosses an await, so the `&mut` and `&T` lifetimes never overlap;
- The freeze publication boundary: a Release-Acquire pair — a reader that loads READY is guaranteed to see every write (it either reads everything or gets `None`, never a half-built state).

**Destruction phase (the concurrent window of each read entry point)**:

What all read paths share: the query entry point clones the `Arc` immediately (a nanosecond-scale borrow that does not cross an await), and the `Arc` count keeps the data alive after the clone; `take` first CAS-transitions to the DESTROYING state — every new read started after that gets `None`. The window of each entry point is the instant "between the get and the completion of the clone":

- **Global snapshots** (`app_container()` / `app_config()`): the only window is an overlap between "get to clone" and the instant of clearing; the cloned `Arc` keeps the container/configuration alive, and after clearing further queries see a hollow shell (the inner cell returns `None` — a safe failure);
- **Event publisher** (`publish`): after cloning the outer `Arc<Vec<_>>` it dispatches across awaits — the data stays alive through `Arc` during dispatch, and clearing only releases the publisher's own reference; the only window is an overlap between "get to clone" and the instant of clearing;
- **Component container queries** (the `get_component` family): the only window is an overlap between each layer's "get to clone" and the instant of `take`; the cloned `Arc<T>` keeps the instance alive, and destruction reports an error through the `try_unwrap` count check rather than causing UB.

**Prerequisites and likelihood of hitting the window**:

- The window can only be reached when a reader violates the lifecycle contract (a task spawned inside a hook and never awaited / a self-created thread — something not brought under framework management) — every legitimate reader is a framework-managed task, already cancelled + awaited into the fold when the run period ends, so no reader exists at `take` time;
- Even when the contract is violated, a container query is a brief operation (the entry point clones the `Arc` immediately; the borrow is nanosecond-scale), so overlapping the take window is a low-probability event.

**Surface B: user unsafe code that lies** — `unsafe impl Send/Sync` (moving a non-thread-safe type across threads), unsafe lifetime extension (a hand-rolled dangling `&'static`), unsafe raw pointers. The framework cannot defend against these; they are the fundamental boundary of Rust unsafe.

Framework-side defenses: the snapshot write side is invisible outside core (`pub(crate)`); assembly-phase reads go through the poll-section guard, and new reads during destruction are rejected at runtime by the DESTROYING state; read-only entry points return `Arc` clones; safe paths fail safely (return `None` / surface an error / panic fail-fast); the destruction-phase window is eliminated by the management contract (violations reaching it are a low-probability event, see above).

### 2. Lifecycle timeline

```text
configuration loading + configuration snapshot installation (app_config window opens)
assemble (plugin extension parameter)
  → create + init (assembly phase: single-task serial, pinned calling thread; the write-side borrow never crosses an await thanks to temporarily remove, and concurrent external reads are rejected by the poll-section guard)
  → container freeze (safe container-query window opens: the registry is entirely read-only)
  → after_all_ready batch (the container is reached through hook parameters; no global snapshot)
  → container snapshot installation (app_container window opens)
  ─────────── run period (safe container-query window: concurrent multi-threaded read-only, zero locks) ───────────
  → container snapshot cleared (app_container window closes)
  → before_destroy batch (the container is reached through hook parameters)
  → caches/indexes cleared (take CAS-transitions to DESTROYING first, after which every new read gets None)
  → destruction loop (reverse topological order destroy_method; query window closed)
  → configuration snapshot cleared (app_config window closes; the last step of the shutdown sequence)
```

### 3. Safe usage windows

| Consumer / access entry | Safe window (container queries) | Behavior outside the window |
|---|---|---|
| **Overall container-query window** | **Container freeze (before the `after_all_ready` batch) → the `before_destroy` batch (inclusive)** — after the freeze the registry is entirely read-only, so queries through any entry point are safe | Before the freeze the assembly phase applies (the registry is writable and must not be queried); once the destruction loop starts the registry is dismantled |
| Hook parameter `&Arc<ComponentContainer>` | The framework passes it in during the `after_all_ready` / `before_destroy` batches, **so it is safe on arrival** | — |
| `AppContext::container()` | The framework passes `ctx` in during components_ready / finalize / startup hooks / shutdown hooks, **so it is safe on arrival** | — |
| Plugin `assemble` | Extension parameters only (components are not created yet; no component API) | Components are unavailable |
| Plugin `shutdown_hook` | No context parameter; holding an `Arc` clone keeps things alive safely | — |
| Inside `destroy_method` | Its own dependencies are accessible (dependents are destroyed later); dependents are unavailable (count check at destruction) | — |
| Global snapshot `app_container()` | **The `after_all_ready` batch (exclusive) → the `before_destroy` batch (exclusive)** — the only entry point where you must judge the window yourself | Returns `None` (inside the batches, use hook parameters) |
| Global snapshot `app_config()` | **From the end of configuration loading → the end of component destruction** (cleared as the last step of the shutdown sequence) | Returns `None`; holders of an `Arc` clone keep it alive |
| Default event publisher | **The `after_all_ready` batch (exclusive) → the `before_destroy` batch (exclusive)** | Dispatch inside the batches depends on execution order (may not be collected yet / already cleared) |

Boundary differences (by access entry point):
- **Overall container-query window**: container freeze (before the `after_all_ready` batch) → the `before_destroy` batch (inclusive). After the freeze the registry is entirely read-only, so queries are always safe; before the freeze the assembly phase applies (the registry is writable and not queryable), and once the destruction loop starts the registry is dismantled (queries degrade).
- **Entry points where the framework passes the reference in need no window check**: the hook parameter `&Arc<ComponentContainer>` of the `after_all_ready` / `before_destroy` batches, and `AppContext::container()` (components_ready / finalize / startup hooks / shutdown hooks) — the framework only passes references in at those moments, so a reference in hand is inside the safe query window and can be used freely.
- **Only the global snapshot entry points require you to judge the window yourself**: `app_container()` is an open interval (installed after the `after_all_ready` batch, cleared before the `before_destroy` batch; inside the batches, use hook parameters instead); `app_config()` has the widest window (end of configuration loading → end of component destruction, the whole lifecycle).
- **The default event publisher is an open interval**: the listener index is collected and cleared inside the publisher's own `after_all_ready` / `before_destroy` callbacks, so dispatch availability for other components during those batches depends on execution order and cannot be guaranteed. A user-defined `EventPublisher` implementation is not bound by this window.

### 4. Non-UB fallbacks (safe paths always fail safely)

| Scenario | Outcome |
|---|---|
| Holding a component instance `Arc` clone past destruction | The count check fails at destruction → **surfaced as an error** |
| Holding a container/configuration `Arc` clone past destruction | Accesses a hollow shell → queries fail safely |
| Sequential snapshot reads after destruction | Returns `None` |
| Starting `Application` a second time in the same process | Snapshot installation panics (fail-fast) |
| Calling `get_mut` after `freeze` / a TypeId downcast failure | Returns `None` |
