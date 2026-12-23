# simple-starter-web

English | [简体中文](README.zh-CN.md)

> **Experimental status**
>
> - This is a 0.x experimental release; the public API may change in breaking ways.

`simple-starter-web` is the **Web plugin module** of simple-starter: it integrates the Axum framework, provides automatic route collection, REST controllers, a unified JSON response and listener extension points, and re-exports all Web macros.

## I. Basic Principles

### 1. Automatic collection of distributed routes

Route definitions live scattered across the controllers of individual modules and are **collected and aggregated automatically** at startup, so `main` never has to mount them centrally:

1. The route macros (`#[get]`, `#[rest_controller]`, etc.) wrap handlers into a `RouteFactory` (`fn(&ComponentContainer) -> Router`; building a route looks up the `State` component) at compile time and collect them statically through `inventory` (registration goes through the hidden `__private::RouteFactory`).
2. `WebPlugin::finalize` consumes the `WebExtensionRegistry` and registers the background task that builds the routes lazily.
3. When the server starts (`build_and_serve`), it walks every `RouteFactory` in the inventory and merges them into a complete Router with `router.merge(...)`.

### 2. Layered construction

The final Router is built in a fixed order (`build_and_serve`):

1. Merge automatically collected routes with manually registered ones
2. Apply route modifiers (extension point)
3. Mount `base_path` (e.g. `/api`)
4. Apply external middleware (business layer, extension point)
5. Apply the framework's built-in `TraceLayer` (log tracing; the level is controlled by `logger.level`)
6. Build the listener via `TcpListenerFactory` (receives the configured `binding`/`port` as-is, so custom implementations can resolve host names or use port `0`; TLS/UDS can be customized)
7. Start `axum::serve` (the startup log reports the actual `local_addr()`) and listen on the `CancellationToken` for graceful shutdown

### 3. Plugin lifecycle

| Phase | Behavior |
|---|---|
| `assemble` | Creates the `WebExtensionRegistry` and moves it into extension storage (`Extensions`) so other plugins can register middleware and route modifiers |
| `finalize` | Once every component is ready: loads the `web` configuration, takes the registry out, obtains the `TcpListenerFactory` from the component container, and registers the server background task |

### 4. How controller parameters are rewritten

`#[rest_controller]` rewrites each mapped method in two parts: the original method keeps its business-visible parameters with extractor wrappers removed—explicit tuple-struct destructuring such as `Path(id): Path<i64>` → `id: i64` or nested `Path((a, b)): Path<(i64, String)>` → `(a, b): (i64, String)` always unwraps to the inner pattern/type, while identifier patterns (`payload: Json<T>`) unwrap only for `Path`/`Query`/`Json`/`Form` and otherwise pass through unchanged; unsupported non-identifier patterns are a compile error. A separate route handler named `__handler` is generated inside an isolated `const` block, binds the original extractor parameters explicitly, pulls the controller from `State<Arc<Controller>>`, calls the rewritten method, and wraps the return value in `Json<T>` automatically.

## II. Exported User-Facing Components and Macros

### 1. WebPlugin (the plugin entry point)

```rust
use simple_starter_core::Application;
use simple_starter_web::{WebPlugin, axum};

fn main() {
    Application::new()
        .register_plugin(WebPlugin::new()
            .add_manual_router_factory(|| axum::Router::new().route("/manual", axum::routing::get(manual_handler)))
            .add_middleware(|router| router.layer(CompressionLayer::new()))
            .add_router_modifier(|router| router.fallback(fallback_handler))
            .set_server_scheme("https"))
        .run();
}
```

| Method | Description |
|---|---|
| `new()` | Creates the plugin |
| `add_manual_router_factory(f)` | Manually mounts a dynamically built route (a supplement to automatic collection) |
| `add_router_modifier(f)` | Registers a route modifier (invoked after all routes are merged and before `base_path`) |
| `add_middleware(f)` | Registers middleware (runs after `base_path`, before the framework `TraceLayer`) |
| `set_server_scheme(s)` | Sets the protocol prefix (e.g. `"https"`; affects the startup log) |

### 2. Free-function route macros: `#[get]` / `#[post]` / `#[put]` / `#[delete]`

Arguments accept both the shorthand `#[get("/path")]` and the key-value form `#[get(path = "/path", state = expr)]`:

```rust
#[get(
    path = "/student/{id}",
    state = simple_starter_core::app_container()
        .expect("global container snapshot must be installed before route registration")
        .get_component::<StudentService>()
        .expect("StudentService component must be registered")
)]
#[json_response]  // automatically wraps the return value in Json
async fn get_student_name(
    axum::extract::Path(id): axum::extract::Path<i64>,
    State(student_service): State<Arc<StudentService>>,
) -> JsonResponse {
    json_response_wrap!(function_name = "get student name by student id", {
        if id == 0 {
            return Err(SimpleAppWebError::new(400, "invalid student id"));
        }
        Ok(student_service.get_student_name(id).await
            .ok_or_else(|| SimpleAppWebError::new(404, "no student name found for this id"))?)
    })
}
```

### 3. REST controller macros: `#[rest_controller]` + `*_mapping`

`#[rest_controller("/api")]` declares the base path; the method-level `#[get_mapping]` / `#[post_mapping]` / `#[put_mapping]` / `#[delete_mapping]` attributes mark routes (the path argument accepts either the shorthand or the key-value form). A controller is itself a component, so dependencies can be injected into it:

```rust
#[component]
pub struct TestController {
    #[inject]
    student_service: Arc<StudentService>,
}

#[rest_controller("/test")]
impl TestController {
    #[post_mapping("/student/add")]
    pub async fn add_student(
        &self,
        extract::Json(student): extract::Json<StudentDto>,
    ) -> JsonResponse {
        json_response_wrap!(function_name = "add student", {
            self.student_service.add(student).await?;
            Ok(())
        })
    }
}
```

### 4. The `#[json_response]` macro

Applies to an `async fn` and wraps the return type `T` in `axum::Json<T>` automatically, so no manual wrapping is needed.

### 5. `JsonResponse` and the `json_response_wrap!` macro

`JsonResponse` is the standard response structure (`{ code, message, service_name, function_name, data }`, serialized in camelCase). `json_response_wrap!` runs an async block and converts its `Result<T, SimpleAppWebError>` into a `JsonResponse`:

- Success: `code`/`message` come from the macro arguments (200 / "operation succeeded" by default), and `data` serializes the business return value
- Failure: the `code`/`message`/`data` carried by `SimpleAppWebError` are used, and the error chain is logged automatically

Supported forms: `json_response_wrap!(code = ..., message = ..., function_name = ..., { ... })` (any combination).

### 6. `SimpleAppWebError` (business errors)

```rust
SimpleAppWebError::new(400, "invalid student id")
    .with_data(json!({ "field": "id" }))
    .with_source(io_error);
```

- `new(code, message)`: creates a base error
- `with_data(serializable)`: attaches business data (lands in the response `data` field)
- `with_source(err)`: associates the underlying error (server-side logging only, never returned to clients)
- Any `std::error::Error` is converted by `From` into a 500 "internal server error"

### 7. Extension points

#### TcpListenerFactory (listener extension)

The default implementation binds plain TCP. Implement this trait and register it as a component to override it (the default implementation is conditionally registered and steps aside as soon as a user-provided implementation exists). `WebPlugin` passes the configured `web.binding` and `web.port` to `bind` as-is (no eager socket-address resolution, so host names and `port = 0` are left to the factory/OS), and logs the actual bound address from `listener.local_addr()` (falling back to `binding:port` if unavailable).

```rust
#[simple_starter_core::component]
pub struct TlsListenerFactory;

#[simple_starter_core::injectable]
#[async_trait::async_trait]
impl TcpListenerFactory for TlsListenerFactory {
    async fn bind(&self, host: &str, port: u16) -> simple_starter_core::anyhow::Result<TcpListener> {
        // build the TLS / UDS listener here
        todo!()
    }
}
```

#### WebExtensionRegistry (route/middleware extension)

Lets other plugins obtain the registry from extension storage (the `assemble` parameter) and register extensions during the `assemble` phase:

```rust
async fn assemble(&mut self, extensions: &mut simple_starter_core::Extensions) -> anyhow::Result<()> {
    extensions.get_mut::<WebExtensionRegistry>()?
        .add_middleware(|router| router.layer(CompressionLayer::new()));
    Ok(())
}
```

## III. Combined Usage Example

The following example ties components, a REST controller and the unified response together (`UserContext` is injected by the security middleware):

```rust
use simple_starter_core::{component, inject, Application};
use simple_starter_web::{json_response_wrap, post_mapping, rest_controller, JsonResponse, WebPlugin};
use simple_starter_web::axum::extract;
use std::sync::Arc;

#[component]
struct StudentService;
impl StudentService {
    async fn add(&self, name: &str) -> anyhow::Result<()> { Ok(()) }
}

#[component]
struct StudentController {
    #[inject]
    student_service: Arc<StudentService>,
}

#[rest_controller("/api")]
impl StudentController {
    #[post_mapping("/student/add")]
    async fn add_student(&self, extract::Json(student): extract::Json<StudentDto>) -> JsonResponse {
        json_response_wrap!(function_name = "add student", {
            self.student_service.add(&student.name).await?;
            Ok(())
        })
    }
}

fn main() {
    Application::new()
        .register_plugin(WebPlugin::new())
        .add_default_config(toml::toml! {
            [web]
            base_path = "/api"
        })
        .run();
}
```

## IV. Configuration Options (the `[web]` node)

```toml
[web]
port = 8080                 # listen port
binding = "0.0.0.0"         # bind address
base_path = "/api"          # global path prefix (empty disables mounting; defaults to empty)
log_include_headers = false # whether to record request/response headers in Trace logs
```
