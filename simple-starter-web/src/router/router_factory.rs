//! Definition of the route factory.
//!
//! Uses the `inventory` crate to collect distributed routes.
//! This allows controllers scattered across modules to register themselves with the main router automatically, decoupling route definition from route registration.
//!
//! ---
//!
//! 路由工厂定义。
//!
//! 利用 `inventory` crate 实现分布路由收集。
//! 使得分散在各个模块中的 Controller 可以自动注册到主路由中，解耦了路由定义与注册逻辑。

use axum::Router;
use simple_starter_core::ComponentContainer;

/// Route factory struct
///
/// Wraps a function pointer that builds an `axum::Router`.
///
/// ---
///
/// 路由工厂结构体
///
/// 包装了一个构建 `axum::Router` 的函数指针。
pub struct RouteFactory {
    /// Route-building function
    ///
    /// This function is called during application startup and returns the `Router` instance of the module.
    /// It receives a reference to the component container: building routes for a rest controller requires
    /// obtaining the controller component instance from the container as the axum `State`.
    ///
    /// ---
    ///
    /// 路由构建函数
    ///
    /// 此函数在应用启动阶段被调用，返回该模块对应的 Router 实例。
    /// 接收组件容器引用：rest controller 的路由构建需要经容器获取
    /// controller 组件实例作为 axum State。
    pub router: fn(&ComponentContainer) -> Router,
}

// 使用 inventory 宏进行收集
// 所有通过 inventory::submit! 提交的 RouteFactory 都会被收集到全局 registry 中。
inventory::collect!(RouteFactory);
