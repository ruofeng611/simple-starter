//! Authentication and authorization middleware.
//!
//! ---
//!
//! 认证与授权中间件。

use std::collections::HashSet;
use std::sync::Arc;

use crate::whitelist::Whitelist;
use simple_starter_core::Injectable;
use simple_starter_core::tracing;
use simple_starter_web::axum::{
    body::Body,
    extract::{MatchedPath, State},
    http,
    http::{Request, StatusCode},
    middleware::Next,
    response::{IntoResponse, Response},
};

/// User context.
///
/// Resolved from the request by `UserInfoProvider` and attached to the request extensions for later use.
///
/// ---
///
/// 用户上下文。
///
/// 由 `UserInfoProvider` 从请求中解析，附加到 Request extensions 中供后续使用。
#[derive(Debug, Clone)]
pub struct UserContext {
    /// Unique user identifier.
    ///
    /// ---
    ///
    /// 用户唯一标识
    pub user_id: String,
    /// Set of resource identifiers owned by the current user.
    ///
    /// ---
    ///
    /// 当前用户拥有的资源标识集合
    pub resource_ids: HashSet<String>,
    /// Whether the user is disabled.
    ///
    /// ---
    ///
    /// 用户是否被禁用
    pub is_disabled: bool,
    /// User expiration time.
    ///
    /// ---
    ///
    /// 用户过期时间
    pub expired_at: Option<std::time::SystemTime>,
    /// Extension fields for business-specific use.
    ///
    /// ---
    ///
    /// 扩展字段，供业务自定义
    pub extra: Option<serde_json::Value>,
}

impl UserContext {
    pub fn has_resource(&self, resource_id: &str) -> bool {
        self.resource_ids.contains(resource_id)
    }

    /// Checks whether the user has expired.
    ///
    /// When `expired_at` is `None` (no expiration time is set), returns `false`, meaning the user never expires.
    ///
    /// ---
    ///
    /// 检查用户是否已过期。
    ///
    /// 当 `expired_at` 为 `None`（未设置过期时间）时，返回 `false`，表示永不过期。
    pub fn is_expired(&self) -> bool {
        self.expired_at
            .is_some_and(|t| t < std::time::SystemTime::now())
    }

    /// Checks whether the user is in a valid state (neither disabled nor expired).
    ///
    /// ---
    ///
    /// 检查用户是否处于有效状态（未禁用且未过期）。
    pub fn is_active(&self) -> bool {
        !self.is_disabled && !self.is_expired()
    }
}

/// User information provider.
///
/// Responsible for resolving the current user context from the HTTP request (for example from a JWT token or a
/// session cookie).
///
/// # Usage
/// This trait has no default implementation; a custom component must be registered, otherwise every request is
/// rejected:
///
/// ```no_run
/// use async_trait::async_trait;
/// use simple_starter_core::{component, injectable};
/// use simple_starter_security::{UserContext, UserInfoProvider};
/// use simple_starter_web::axum::http;
///
/// #[component]
/// pub struct MyUserInfoProvider;
///
/// #[injectable]
/// #[async_trait]
/// impl UserInfoProvider for MyUserInfoProvider {
///     async fn get_user_context(&self, parts: &http::request::Parts) -> Option<UserContext> {
///         // Resolve the user context from a header / cookie
///         todo!()
///     }
/// }
/// ```
///
/// ---
///
/// 用户信息提供者。
///
/// 负责从 HTTP 请求中解析出当前用户上下文（如从 JWT Token、Session Cookie 等）。
///
/// # 使用方式
/// 本接口无默认实现，必须注册自定义组件，否则所有请求将被拒绝：
///
/// ```no_run
/// use async_trait::async_trait;
/// use simple_starter_core::{component, injectable};
/// use simple_starter_security::{UserContext, UserInfoProvider};
/// use simple_starter_web::axum::http;
///
/// #[component]
/// pub struct MyUserInfoProvider;
///
/// #[injectable]
/// #[async_trait]
/// impl UserInfoProvider for MyUserInfoProvider {
///     async fn get_user_context(&self, parts: &http::request::Parts) -> Option<UserContext> {
///         // 从 Header / Cookie 中解析用户上下文
///         todo!()
///     }
/// }
/// ```
#[async_trait::async_trait]
pub trait UserInfoProvider: Injectable {
    /// Resolves the user context from the request metadata.
    ///
    /// Takes `&http::request::Parts` rather than `&Request<Body>` so that the `async_trait` future does not become
    /// non-`Send` because `Body` is not `Sync`.
    ///
    /// ---
    ///
    /// 从请求元信息中解析用户上下文。
    ///
    /// 使用 `&http::request::Parts` 而非 `&Request<Body>`，
    /// 以规避 `Body` 非 `Sync` 导致 `async_trait` Future 非 `Send` 的问题。
    async fn get_user_context(&self, parts: &http::request::Parts) -> Option<UserContext>;
}

/// Permission checker.
///
/// Implemented by the user to decide, based on the user context and the current resource identifier, whether the
/// request may proceed.
///
/// The default implementation `DefaultPermissionChecker` checks the `resource_ids` set of the user context directly.
///
/// ---
///
/// 权限检查器。
///
/// 由使用者实现，根据用户上下文和当前资源标识决定是否放行。
///
/// 默认实现 `DefaultPermissionChecker` 直接检查用户上下文的 `resource_ids` 集合。
#[async_trait::async_trait]
pub trait PermissionChecker: Injectable {
    /// Checks whether the user is allowed to access the specified resource.
    ///
    /// ---
    ///
    /// 检查用户是否有权访问指定资源。
    async fn check(&self, user_ctx: &UserContext, resource_id: &str) -> bool;
}

/// Default permission checker.
///
/// Decides by calling [`UserContext::has_resource`] directly.
///
/// It joins the component assembly through conditional registration: this default implementation is registered when
/// the user provides no [`PermissionChecker`] implementation, and otherwise automatically steps aside in favor of the
/// user implementation.
///
/// ---
///
/// 默认权限检查器。
///
/// 直接调用 [`UserContext::has_resource`] 进行判断。
///
/// 以条件注册方式参与组件装配：当用户未提供任何 [`PermissionChecker`] 实现时注册本默认实现，
/// 否则自动退位让位给用户实现。
#[simple_starter_macro::component(condition = simple_starter_core::ComponentCondition::on_missing_trait::<dyn PermissionChecker>())]
pub struct DefaultPermissionChecker;

#[simple_starter_macro::injectable]
#[async_trait::async_trait]
impl PermissionChecker for DefaultPermissionChecker {
    async fn check(&self, user_ctx: &UserContext, resource_id: &str) -> bool {
        user_ctx.has_resource(resource_id)
    }
}

/// Security error type.
///
/// Enumerates every authorization/authentication error that may occur in the middleware so that
/// [`SecurityErrorHandler`] can handle each of them precisely.
///
/// ---
///
/// 安全错误类型。
///
/// 枚举中间件中所有可能发生的授权/认证错误，供 [`SecurityErrorHandler`] 精确处理。
#[derive(Debug, Clone, thiserror::Error)]
pub enum SecurityError {
    /// The user is disabled.
    ///
    /// ---
    ///
    /// 用户被禁用。
    #[error("User '{user_id}' is disabled")]
    UserDisabled { user_id: String },
    /// The user session has expired.
    ///
    /// ---
    ///
    /// 用户会话已过期。
    #[error("User '{user_id}' has expired")]
    UserExpired { user_id: String },
    /// The `MatchedPath` of the current request is not available.
    ///
    /// ---
    ///
    /// 无法获取当前请求的 MatchedPath。
    #[error("MatchedPath not available")]
    MatchedPathUnavailable,
    /// No resource is registered for the request path.
    ///
    /// ---
    ///
    /// 请求路径未注册对应资源。
    #[error("No resource registered for path pattern '{pattern}'")]
    ResourceNotFound { pattern: String },
    /// The permission check failed.
    ///
    /// ---
    ///
    /// 权限校验不通过。
    #[error("User '{user_id}' denied access to resource '{resource_id}'")]
    PermissionDenied {
        user_id: String,
        resource_id: String,
    },
}

/// Security error handler.
///
/// Lets the user customize the HTTP response returned when authentication or authorization fails, for example a JSON
/// body carrying a business status code instead of the fixed 401/403 status codes.
///
/// ---
///
/// 安全错误处理器。
///
/// 允许使用者自定义认证/授权失败时的 HTTP 响应，
/// 例如返回带有业务状态码的 JSON 结构体，而非固定的 401/403 状态码。
#[async_trait::async_trait]
pub trait SecurityErrorHandler: Injectable {
    /// Response for an unauthenticated request (no valid user context).
    ///
    /// ---
    ///
    /// 未认证（无有效用户上下文）时的响应。
    async fn unauthorized(&self, parts: &http::request::Parts) -> Response;

    /// Response for a request without permission (the resource does not exist, no permission checker is configured,
    /// or the check failed).
    ///
    /// The `error` argument provides the precise error kind and diagnostic information for logging or custom error
    /// messages.
    ///
    /// ---
    ///
    /// 无权限（资源不存在、未配置检查器、或检查不通过）时的响应。
    ///
    /// `error` 参数提供精确的错误类型与诊断信息，可用于日志或自定义错误消息。
    async fn forbidden(&self, parts: &http::request::Parts, error: &SecurityError) -> Response;
}

/// Default error handler.
///
/// Returns the standard HTTP 401/403 status codes directly.
///
/// It joins the component assembly through conditional registration: this default implementation is registered when
/// the user provides no [`SecurityErrorHandler`] implementation, and otherwise automatically steps aside in favor of
/// the user implementation.
///
/// ---
///
/// 默认错误处理器。
///
/// 直接返回标准的 HTTP 401/403 状态码。
///
/// 以条件注册方式参与组件装配：当用户未提供任何 [`SecurityErrorHandler`] 实现时注册本默认实现，
/// 否则自动退位让位给用户实现。
#[simple_starter_macro::component(condition = simple_starter_core::ComponentCondition::on_missing_trait::<dyn SecurityErrorHandler>())]
pub struct DefaultSecurityErrorHandler;

#[simple_starter_macro::injectable]
#[async_trait::async_trait]
impl SecurityErrorHandler for DefaultSecurityErrorHandler {
    async fn unauthorized(&self, _parts: &http::request::Parts) -> Response {
        StatusCode::UNAUTHORIZED.into_response()
    }

    async fn forbidden(&self, _parts: &http::request::Parts, _error: &SecurityError) -> Response {
        StatusCode::FORBIDDEN.into_response()
    }
}

/// Shared state of the middleware.
///
/// ---
///
/// 中间件共享状态。
#[derive(Clone)]
pub struct SecurityMiddlewareState {
    pub whitelist: Whitelist,
    pub user_info_provider: Option<Arc<dyn UserInfoProvider>>,
    pub permission_checker: Arc<dyn PermissionChecker>,
    /// Resource index keyed by `(path_pattern -> (HTTP_METHOD -> resource_id))`.
    ///
    /// ---
    ///
    /// 资源映射表：`path_pattern -> (HTTP_METHOD -> resource_id)`
    pub resource_map:
        Arc<std::collections::HashMap<String, std::collections::HashMap<String, String>>>,
    pub error_handler: Arc<dyn SecurityErrorHandler>,
    /// Whether security-related warning logs are printed.
    ///
    /// ---
    ///
    /// 是否打印安全相关的警告日志
    pub log_warn: bool,
}

/// Security global middleware.
///
/// Execution flow:
/// 1. Whitelist check → pass through
/// 2. Resolve the user context → 401 if absent
/// 3. User status check (disabled/expired) → 403 if invalid
/// 4. Permission check → 403 if denied
///
/// ---
///
/// Security 全局中间件。
///
/// 执行流程：
/// 1. 白名单检查 → 放行
/// 2. 解析用户上下文 → 无则 401
/// 3. 用户状态检查（禁用/过期） → 无效则 403
/// 4. 权限检查 → 无则 403
pub async fn security_middleware(
    State(state): State<SecurityMiddlewareState>,
    matched_path: Option<MatchedPath>,
    req: Request<Body>,
    next: Next,
) -> Response {
    // === 阶段 1: 白名单检查（纯借用检查，零堆分配） ===
    if state
        .whitelist
        .is_allowed(req.method().as_str(), req.uri().path())
    {
        return next.run(req).await;
    }

    // === 阶段 2: 拆分请求，避免 &Request<Body> 非 Send 问题 ===
    let (parts, body) = req.into_parts();

    // === 阶段 3: 解析用户上下文 ===
    let user_ctx = match state.user_info_provider {
        Some(ref provider) => match provider.get_user_context(&parts).await {
            Some(ctx) => ctx,
            None => {
                return state.error_handler.unauthorized(&parts).await;
            }
        },
        None => {
            if state.log_warn {
                tracing::warn!(
                    "SecurityPlugin: UserInfoProvider not configured, rejecting request"
                );
            }
            return state.error_handler.unauthorized(&parts).await;
        }
    };

    // === 阶段 4: 用户状态检查 ===
    if user_ctx.is_disabled {
        if state.log_warn {
            tracing::warn!("SecurityPlugin: User '{}' is disabled", user_ctx.user_id);
        }
        return state
            .error_handler
            .forbidden(
                &parts,
                &SecurityError::UserDisabled {
                    user_id: user_ctx.user_id.clone(),
                },
            )
            .await;
    }
    if user_ctx.is_expired() {
        if state.log_warn {
            tracing::warn!("SecurityPlugin: User '{}' has expired", user_ctx.user_id);
        }
        return state
            .error_handler
            .forbidden(
                &parts,
                &SecurityError::UserExpired {
                    user_id: user_ctx.user_id.clone(),
                },
            )
            .await;
    }

    // === 阶段 5: 权限检查 ===
    let pattern = match matched_path.as_ref() {
        Some(mp) => mp.as_str(),
        None => {
            if state.log_warn {
                tracing::warn!(
                    "SecurityPlugin: MatchedPath not available for {} {}",
                    parts.method.as_str(),
                    parts.uri.path()
                );
            }
            return state
                .error_handler
                .forbidden(&parts, &SecurityError::MatchedPathUnavailable)
                .await;
        }
    };

    let method_str = parts.method.as_str();
    let resource_id = match state
        .resource_map
        .get(pattern)
        .and_then(|methods| methods.get(method_str))
    {
        Some(id) => id.as_str(),
        None => {
            if state.log_warn {
                tracing::warn!(
                    "SecurityPlugin: No resource registered for {} '{}'",
                    method_str,
                    pattern
                );
            }
            return state
                .error_handler
                .forbidden(
                    &parts,
                    &SecurityError::ResourceNotFound {
                        pattern: pattern.to_string(),
                    },
                )
                .await;
        }
    };

    let allowed = state.permission_checker.check(&user_ctx, resource_id).await;

    if !allowed {
        if state.log_warn {
            tracing::warn!(
                "SecurityPlugin: User '{}' denied access to resource '{}'",
                user_ctx.user_id,
                resource_id
            );
        }
        return state
            .error_handler
            .forbidden(
                &parts,
                &SecurityError::PermissionDenied {
                    user_id: user_ctx.user_id.clone(),
                    resource_id: resource_id.to_string(),
                },
            )
            .await;
    }

    // === 阶段 6: 重建请求，附加用户上下文，放行 ===
    let mut req = Request::from_parts(parts, body);
    req.extensions_mut().insert(user_ctx);
    next.run(req).await
}
