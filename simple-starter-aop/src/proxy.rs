//! Component processor wrapper that creates the original instance and exposes a generated proxy.
//!
//! ---
//!
//! 创建原实例并暴露宏生成代理的组件处理器包装器。

use anyhow::anyhow;
use async_trait::async_trait;
use simple_starter_core::{ComponentContainer, ComponentProcessor};
use std::any::{Any, TypeId};
use std::sync::Arc;

/// Component processor that creates the original instance and exposes a generated proxy
///
/// ---
///
/// 创建原实例并暴露宏生成代理的组件处理器
pub struct ProxyProcessor<T: Any + Send + Sync, P: Any + Send + Sync> {
    inner: Box<dyn ComponentProcessor>,
    proxy: Option<Arc<P>>,
    make: fn(Arc<T>, &ComponentContainer, String) -> anyhow::Result<P>,
    component_name: String,
}

impl<T: Any + Send + Sync, P: Any + Send + Sync> ProxyProcessor<T, P> {
    /// Creates a proxy processor around an existing component processor
    ///
    /// ---
    ///
    /// 围绕已有组件处理器创建代理处理器
    pub fn new(
        inner: Box<dyn ComponentProcessor>,
        make: fn(Arc<T>, &ComponentContainer, String) -> anyhow::Result<P>,
        component_name: String,
    ) -> Self {
        Self {
            inner,
            proxy: None,
            make,
            component_name,
        }
    }
}

#[async_trait]
impl<T: Any + Send + Sync, P: Any + Send + Sync> ComponentProcessor for ProxyProcessor<T, P> {
    async fn create(
        &mut self,
        container: Arc<ComponentContainer>,
        config: Arc<simple_starter_core::toml::Value>,
    ) -> anyhow::Result<()> {
        self.inner.create(Arc::clone(&container), config).await?;

        let arc_any = self
            .inner
            .get_inner_arc_any()
            .ok_or_else(|| anyhow!("Proxy target instance is not available after create"))?;
        let arc_target = arc_any.downcast::<T>().map_err(|_| {
            anyhow!(
                "Aspect target instance type mismatch: expected {}",
                std::any::type_name::<T>()
            )
        })?;

        // create 只执行一次：名称直接移入代理，避免额外分配
        let component_name = std::mem::take(&mut self.component_name);
        self.proxy = Some(Arc::new((self.make)(
            arc_target,
            &container,
            component_name,
        )?));
        Ok(())
    }

    async fn init(&mut self) -> anyhow::Result<()> {
        self.inner.init().await
    }

    async fn destroy(&mut self) -> anyhow::Result<()> {
        // Release the proxy first: the original wrapper can only unwrap its Arc<T> when no other
        // holder remains (the proxy keeps one reference to the target).
        self.proxy = None;
        self.inner.destroy().await
    }

    fn as_any(&self) -> &dyn Any {
        self
    }

    fn get_inner_arc_any(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        self.proxy
            .as_ref()
            .map(|proxy| proxy.clone() as Arc<dyn Any + Send + Sync>)
    }

    fn type_id(&self) -> TypeId {
        TypeId::of::<P>()
    }

    fn declared_type_id(&self) -> TypeId {
        TypeId::of::<T>()
    }

    fn get_declared_inner_arc_any(&self) -> Option<Arc<dyn Any + Send + Sync>> {
        self.inner.get_inner_arc_any()
    }
}
