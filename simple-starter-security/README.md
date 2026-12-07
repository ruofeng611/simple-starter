# simple-starter-security

English | [简体中文](README.zh-CN.md)

> **Experimental status and unsafe boundaries**
>
> - This is a 0.x experimental release; the public API may change in breaking ways.
> - Trait injection reconstructs `Arc<dyn Trait>` by recording the vtable and the data pointer at the moment of trait object coercion, which relies on the current fat-pointer layout of Rust. That layout is neither a language-standard guarantee nor a stable ABI — run the tests before upgrading the compiler.
> - A reconstructed vtable is valid only inside the current process; it must never be persisted or passed across processes.

`simple-starter-security` is the **security plugin module** of simple-starter: it provides compile-time resource collection, runtime whitelist bypass, user authentication and permission checks, integrates into the Web service as Axum middleware, and re-exports every security macro.

## I. How it works

### 1. Compile-time resource collection

Security resources (the permission metadata of an endpoint) are collected statically **at compile time** through `inventory`:

1. The `#[security]` / `#[security_controller]` + `#[security_resource]` macros expand into a `ResourceEntry` (`path_pattern` + `resource_id` + `resource_name` + module info) and register it via `submit!`.
2. During `SecurityPlugin::components_ready`, the plugin walks every collected inventory entry and builds the `path_pattern -> resource_id` map (validating path uniqueness at runtime).
3. At permission-check time the Axum `MatchedPath` supplies the actually matched route pattern, which is looked up directly in the map to obtain the `resource_id` with zero reflection overhead.

### 2. Middleware execution flow

The security middleware intercepts requests before the business handler and executes, in order:

1. Whitelist check: a whitelist hit passes through immediately
2. User context resolution: `UserInfoProvider` parses it from request headers/tokens; a failure returns 401
3. User status check: disabled or expired returns 403
4. Permission check: `MatchedPath` → `resource_id` → `PermissionChecker::check`; a failure returns 403
5. Pass through: attach `UserContext` to the request extensions (handlers read it via `extract::Extension<UserContext>`)

### 3. Base path concatenation

`BasePathProvider` (which reads `web.base_path` by default) supplies the base path; during the `components_ready` phase it is concatenated with resource paths (e.g. `/api` + `/test/student/add`), so that `MatchedPath` matches the resource map keys exactly.

### 4. Collaboration interfaces and override semantics

All four collaboration interfaces are obtained from the **component registry** (trait object injection):

| Interface | Default implementation | Behavior when not provided |
|---|---|---|
| `UserInfoProvider` | none | **rejects every request** (the user must provide one) |
| `PermissionChecker` | yes (checks the `resource_ids` set) | the default implementation is used automatically |
| `SecurityErrorHandler` | yes (returns standard 401/403) | the default implementation is used automatically |
| `BasePathProvider` | yes (reads `web.base_path`) | the default implementation is used automatically |

The default implementations register conditionally through `on_missing_trait`: they step aside as soon as the user registers a custom implementation and take effect otherwise.

## II. Exported components and macros for users

### 1. SecurityPlugin (plugin entry point)

```rust
use simple_starter_core::Application;
use simple_starter_security::SecurityPlugin;
use simple_starter_web::WebPlugin;

fn main() {
    Application::new()
        .register_plugin(WebPlugin::new())     // SecurityPlugin depends on WebPlugin (topological sort handles it automatically)
        .register_plugin(SecurityPlugin::new()
            .add_whitelist(Some("GET"), "/health")   // exact match
            .add_whitelist(None, "/public/*"))       // prefix match, None = all methods
        .run();
}
```

| Method | Description |
|---|---|
| `new()` | creates the plugin |
| `add_whitelist(method, path)` | adds a whitelist entry: `method` = `None` matches all methods; a `path` ending with `/*` is a prefix match, otherwise an exact match |
| `collect_resources()` | static method returning every `ResourceEntry` collected at compile time (callable at any time) |

### 2. Security macros

#### `#[security_controller]` + `#[security_resource]` (impl block form)

`#[security_controller]` must be placed **outside** `#[rest_controller]` (attribute macros execute outside → in); only methods explicitly marked with `#[security_resource]` get a resource registered:

```rust
use simple_starter_security::{security_controller, security_resource};

#[security_controller]
#[rest_controller("/test")]
impl TestController {
    #[post_mapping("/student/add")]
    #[security_resource]
    pub async fn add_student(&self) -> JsonResponse { /* protected resource */ }
}
```

The resource id defaults to `Controller name::method name` (e.g. `TestController::add_student`) and can be overridden with `#[security_resource(resource_id = "...", resource_name = "...")]`.

#### `#[security]` (free function form)

Applies to free functions and must be combined with `#[get]` / `#[post]` / `#[put]` / `#[delete]`:

```rust
#[security(resource_id = "student_query", resource_name = "学生查询")]
#[get("/student/{id}")]
#[json_response]
async fn get_student(axum::extract::Path(id): axum::extract::Path<i64>) -> JsonResponse { /* ... */ }
```

### 3. UserContext (user context)

Built by `UserInfoProvider`, attached to the request by the middleware, and read by handlers through `extract::Extension<UserContext>`:

```rust
pub struct UserContext {
    pub user_id: String,                        // unique user identifier
    pub resource_ids: HashSet<String>,          // set of resource ids the user holds
    pub is_disabled: bool,                      // whether the user is disabled
    pub expired_at: Option<std::time::SystemTime>, // expiration time (None = never expires)
    pub extra: Option<serde_json::Value>,       // business-specific extension fields
}

impl UserContext {
    pub fn has_resource(&self, resource_id: &str) -> bool;
    pub fn is_expired(&self) -> bool;
    pub fn is_active(&self) -> bool;   // !is_disabled && !is_expired()
}
```

### 4. SecurityError (security error type)

Every error produced by the middleware is handled precisely by `SecurityErrorHandler`:

| Variant | Scenario |
|---|---|
| `UserDisabled { user_id }` | the user is disabled |
| `UserExpired { user_id }` | the session has expired |
| `MatchedPathUnavailable` | the matched route pattern is unavailable |
| `ResourceNotFound { pattern }` | no resource is registered for the path |
| `PermissionDenied { user_id, resource_id }` | the permission check failed |

## III. Extension points (custom implementations of the collaboration interfaces)

### 1. UserInfoProvider (required)

There is no default implementation; a custom component must be registered (otherwise every request is rejected):

```rust
#[component]
pub struct JwtUserInfoProvider;

#[injectable]
#[async_trait::async_trait]
impl UserInfoProvider for JwtUserInfoProvider {
    async fn get_user_context(&self, parts: &http::request::Parts) -> Option<UserContext> {
        let user_id = parts.headers.get("user-id")?.to_str().ok()?.to_string();
        Some(UserContext {
            user_id,
            resource_ids: HashSet::new(),
            is_disabled: false,
            expired_at: None,
            extra: None,
        })
    }
}
```

### 2. PermissionChecker (optional, custom check logic)

```rust
#[component]
pub struct MyPermissionChecker;

#[injectable]
#[async_trait::async_trait]
impl PermissionChecker for MyPermissionChecker {
    async fn check(&self, user_ctx: &UserContext, resource_id: &str) -> bool {
        // custom RBAC / ABAC logic
        user_ctx.has_resource(resource_id)
    }
}
```

### 3. SecurityErrorHandler (optional, custom error responses)

```rust
#[component]
pub struct JsonSecurityErrorHandler;

#[injectable]
#[async_trait::async_trait]
impl SecurityErrorHandler for JsonSecurityErrorHandler {
    async fn unauthorized(&self, parts: &http::request::Parts) -> axum::response::Response {
        let resp = JsonResponse {
            code: 401,
            message: "未认证，请登录后访问".to_string(),
            data: Some(serde_json::json!({ "path": parts.uri.path() })),
            ..Default::default()
        };
        (http::StatusCode::UNAUTHORIZED, axum::Json(resp)).into_response()
    }

    async fn forbidden(&self, parts: &http::request::Parts, error: &SecurityError) -> axum::response::Response {
        let resp = JsonResponse {
            code: 403,
            message: format!("权限不足: {}", error),
            data: Some(serde_json::json!({ "detail": format!("{:?}", error) })),
            ..Default::default()
        };
        (http::StatusCode::FORBIDDEN, axum::Json(resp)).into_response()
    }
}
```

### 4. BasePathProvider (optional, custom base path)

```rust
#[component]
pub struct FixedBasePathProvider;

#[injectable]
impl BasePathProvider for FixedBasePathProvider {
    fn base_path(&self) -> String { "/v2".to_string() }
}
```

## IV. Combined usage example

The following example combines user context resolution, a custom JSON error response, protected resources and a startup hook that initializes the permission cache:

```rust
use simple_starter_core::{component, injectable, Application, anyhow};
use simple_starter_security::{SecurityPlugin, UserContext, UserInfoProvider, SecurityErrorHandler, SecurityError};
use simple_starter_web::WebPlugin;
use std::collections::HashSet;

// 1. Custom user info provider (resolves from the user-id request header)
#[component]
pub struct UserInfoProviderImpl;
#[injectable]
#[async_trait::async_trait]
impl UserInfoProvider for UserInfoProviderImpl {
    async fn get_user_context(&self, parts: &http::request::Parts) -> Option<UserContext> {
        let user_id = parts.headers.get("user-id")?.to_str().ok()?.to_string();
        Some(UserContext {
            user_id,
            resource_ids: HashSet::new(),
            is_disabled: false,
            expired_at: None,
            extra: None,
        })
    }
}

fn main() {
    Application::new()
        .register_plugin(WebPlugin::new())
        .register_plugin(SecurityPlugin::new()
            .add_whitelist(Some("GET"), "/health"))
        // Startup hook: initialize permission data once components are ready (user_id "1" holds every resource permission)
        .add_startup_hook(|_ctx| async move {
            let resources = SecurityPlugin::collect_resources();
            // grant every resource_id to user_id "1" ...
            Ok(())
        })
        .run();
}
```

## V. Configuration (`[security]` section)

```toml
[security]
log_warn = true   # whether to log security warnings (disabled user, resource not found, insufficient permission, etc.)
```
