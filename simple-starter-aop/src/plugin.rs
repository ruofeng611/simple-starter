//! AOP plugin: registers the aspect definition transformer during `assemble`.
//!
//! ---
//!
//! AOP 插件：在 `assemble` 阶段注册切面定义转换器。

use crate::registration::AspectTransformer;
use async_trait::async_trait;
use simple_starter_core::{DefinitionTransformerRegistry, Extensions, Plugin, anyhow};

/// AOP plugin.
///
/// Registers the aspect transformer into [`DefinitionTransformerRegistry`] so `#[aspect]` proxies
/// are installed during definition transformation. Without this plugin, aspect registrations are
/// not applied.
///
/// ---
///
/// AOP 插件
///
/// 在 `assemble` 阶段把切面转换器注册到 [`DefinitionTransformerRegistry`]，使 `#[aspect]`
/// 代理在定义变换期安装。不注册本插件时，切面注册不会生效。
#[derive(Default)]
pub struct AopPlugin;

impl AopPlugin {
    /// Creates a plugin instance
    ///
    /// ---
    ///
    /// 创建插件实例
    pub fn new() -> Self {
        Self
    }
}

#[async_trait]
impl Plugin for AopPlugin {
    fn name(&self) -> &'static str {
        "AopPlugin"
    }

    async fn assemble(&mut self, extensions: &mut Extensions) -> anyhow::Result<()> {
        let registry = extensions
            .get_mut::<DefinitionTransformerRegistry>()
            .ok_or_else(|| anyhow::anyhow!("DefinitionTransformerRegistry is not pre-installed"))?;
        registry.register(Box::new(AspectTransformer))?;
        Ok(())
    }
}
