//! Method invocation context shared by all aspect kinds.
//!
//! ---
//!
//! 所有切面种类共用的方法调用上下文。

/// Context of one intercepted method call
///
/// ---
///
/// 单次被拦截方法调用的上下文
#[derive(Debug, Clone, Copy)]
pub struct MethodContext<'a> {
    /// Target component instance name (the definition name)
    ///
    /// ---
    ///
    /// 目标组件实例名（定义名）
    pub component: &'a str,
    /// Method name
    ///
    /// ---
    ///
    /// 方法名
    pub method: &'static str,
}

impl<'a> MethodContext<'a> {
    /// Creates a method context
    ///
    /// ---
    ///
    /// 创建方法上下文
    pub const fn new(component: &'a str, method: &'static str) -> Self {
        Self { component, method }
    }
}
