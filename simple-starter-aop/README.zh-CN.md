# simple-starter-aop

simple-starter 的方法级 AOP 插件：提供可访问原参数元组与强类型返回值的强类型切面、不访问参数/返回值的轻量 `before` / `after` 切面，以及 `#[aspect]` / `#[advise]` 宏。

## 使用方式

在应用上注册 `AopPlugin`（不注册时 `#[aspect]` 注册不会生效）：

```rust
fn main() {
    simple_starter_core::Application::new()
        .register_plugin(simple_starter_aop::AopPlugin::new())
        .run();
}
```

定义业务接口、组件与切面：

```rust
use simple_starter_aop::{Around, MethodContext, aspect};
use simple_starter_core::{Injectable, anyhow, component};

#[async_trait]
pub trait Greeter: Injectable {
    async fn greet(&self, name: String, times: u8) -> anyhow::Result<String>;
}

#[component]
pub struct GreeterImpl;

#[aspect(advice = [AuditAspect])]
#[async_trait]
impl Greeter for GreeterImpl {
    #[advise(LogAspect)]
    async fn greet(&self, name: String, times: u8) -> anyhow::Result<String> {
        Ok(format!("{name}-{times}"))
    }

    async fn ping(&self) -> anyhow::Result<()> {
        Ok(())
    }
}

#[component]
pub struct LogAspect;

#[async_trait]
impl Around for LogAspect {
    async fn around<A, R, F, Fut>(
        &self,
        ctx: &MethodContext<'_>,
        args: A,
        next: F,
    ) -> anyhow::Result<R>
    where
        A: std::fmt::Debug + Clone + Send + Sync + std::any::Any,
        R: std::fmt::Debug + Send + std::any::Any,
        F: FnOnce(A) -> Fut + Send,
        Fut: std::future::Future<Output = anyhow::Result<R>> + Send,
    {
        tracing::debug!(component = ctx.component, method = ctx.method, ?args);
        let result = next(args).await;
        tracing::debug!(?result);
        result
    }
}
```

## 语义

- `#[aspect(advice = [A, B])]` 的全局 advice 应用于 impl 的所有方法（外层，按书写顺序）；
- 方法上的 `#[advise(C, D)]` 追加方法级 advice（内层，按书写顺序）；同类型 advice 只执行一次；
- `A` 是按声明顺序组成的参数元组；`R` 是原返回类型（`anyhow::Result<String>` 时为 `String`）；
- advice 收到 owned `args`，可通过 `Any::downcast_mut` 观察或修改；调用一次 `next(args)` 后也可观察/修改强类型返回值；
- advice 组件按具体类型解析（`resolve_advice`），与组件名无关；每种 advice 类型必须恰好有一个组件实例；
- `MethodContext` 携带组件实例名与方法名，用于日志和分支。

## 轻量切面（不访问参数/返回值）

使用 `#[aspect(mode = "simple", ...)]` 配合 `SimpleAspect`（对象安全的 `before` / `after` 钩子）。参数与返回值不做装箱、克隆或检查，因此不需要 `Clone`/`Debug`/`Any` 约束；方法仍要求 `async`、`&self`、非泛型、返回 `anyhow::Result<T>`：

```rust
#[component]
pub struct LogAspect;

#[async_trait]
impl SimpleAspect for LogAspect {
    async fn before(&self, ctx: &MethodContext<'_>) -> anyhow::Result<()> { Ok(()) }

    async fn after(
        &self,
        ctx: &MethodContext<'_>,
        error: Option<&anyhow::Error>,
    ) -> anyhow::Result<()> {
        if let Some(error) = error {
            tracing::warn!(?ctx, "failed: {error:#}");
        }
        Ok(())
    }
}

#[aspect(mode = "simple", advice = [LogAspect])]
#[async_trait]
impl Greeter for GreeterImpl {
    #[advise(TraceAspect)]
    async fn greet(&self, name: String, times: u8) -> anyhow::Result<String> {
        Ok(format!("{name}-{times}"))
    }
}
```

顺序：全局 `before` → 方法级 `before` → 目标方法 → 方法级 `after`（逆序）→ 全局 `after`（逆序）。`after` 成功时收到 `None`，失败时收到 `Some(&error)`（借用，不克隆；可用 `to_string()`、`chain()`、`downcast_ref::<T>()` 检查）。`before` 出错会否决调用；某个 `before` 失败时，已进入的 `after` 会收到 `Some(&error)` 做补偿。`after` 出错会把成功调用变为错误，而方法本身的错误优先。同一个 impl 只使用一种模式（强类型或轻量）。

## 约束

- `#[aspect]` 必须是 impl 最外层属性；原 impl 不能写 `#[injectable]`；
- 被通知方法（存在全局 advice 时为所有方法）必须为 `async`、`&self`、非泛型、返回 `anyhow::Result<T>`；
- 强类型切面（`typed`）：参数必须满足 `Debug + Clone + Send + Sync + 'static`，返回值必须满足 `Debug + Send + 'static`；轻量切面（`simple`）没有这些约束；
- 不支持重试（`next` 是 `FnOnce`）；
- 消费方按 trait 注入（`Arc<dyn Trait>`）；具体类型注入不可用；
- 原类型内部自调用不经过代理。

## 模块结构

- `typed/`：可访问参数/返回值的 `Around` 协议；
- `simple/`：不访问参数/返回值的轻量 `SimpleAspect`（`before` / `after(ctx, Option<&anyhow::Error>)`）与 `run_simple` 执行器；
- `context`：所有切面共用的 `MethodContext`；
- `proxy`：所有切面共用的 `ProxyProcessor`；
- `registration`：`AspectRegistration`、`AspectTransformer`、`resolve_advice`；
- `plugin`：`AopPlugin`。

切面转换器是 `order = i32::MAX` 的 `DefinitionTransformer`，在其他转换器之后执行，因此动态生成的同类型定义也会被代理。`init` / `destroy` 转发给原处理器；按声明类型登记的生命周期回调仍会执行；条件快照同时登记声明类型与运行期实例类型（这两项为 core 侧通用能力）。
