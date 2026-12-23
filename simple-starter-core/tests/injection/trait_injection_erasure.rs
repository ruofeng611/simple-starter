//! trait 注入（安全类型擦除）：
//! 覆盖同类型多 trait 注册、按名注入、provider 参数注入、容器查询 API、
//! 实例身份保持（trait 查询与具体类型查询指向同一实例）以及缺失/歧义错误。

use simple_starter_core::{
    Application, ComponentError, Injectable, anyhow, component, injectable, provider,
};
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};

static OBSERVED: Mutex<BTreeMap<&'static str, String>> = Mutex::new(BTreeMap::new());

fn record(key: &'static str, value: impl Into<String>) {
    OBSERVED.lock().unwrap().insert(key, value.into());
}

trait UniqueApi: Injectable {
    fn label(&self) -> &'static str;
}

trait NamedApi: Injectable {
    fn label(&self) -> &'static str;
}

trait TagApi: Injectable {
    fn tag(&self) -> &'static str;
}

trait AmbiguousApi: Injectable {}

trait MissingApi: Injectable {}

#[component(destroy_method = "destroy")]
struct Alpha;

impl Alpha {
    async fn destroy(self) -> anyhow::Result<()> {
        record("destroy.alpha", "ok");
        Ok(())
    }
}

#[component(destroy_method = "destroy")]
struct Beta;

impl Beta {
    async fn destroy(self) -> anyhow::Result<()> {
        record("destroy.beta", "ok");
        Ok(())
    }
}

#[injectable]
impl UniqueApi for Alpha {
    fn label(&self) -> &'static str {
        "unique-alpha"
    }
}

#[injectable]
impl NamedApi for Alpha {
    fn label(&self) -> &'static str {
        "alpha"
    }
}

#[injectable]
impl NamedApi for Beta {
    fn label(&self) -> &'static str {
        "beta"
    }
}

#[injectable]
impl TagApi for Alpha {
    fn tag(&self) -> &'static str {
        "tag-alpha"
    }
}

#[injectable]
impl AmbiguousApi for Alpha {}

#[injectable]
impl AmbiguousApi for Beta {}

#[component(init_method = "init", destroy_method = "destroy")]
struct Consumer {
    #[inject]
    unique: Arc<dyn UniqueApi>,
    #[inject(name = "Beta")]
    named_beta: Arc<dyn NamedApi>,
    #[inject]
    all_named: Vec<Arc<dyn NamedApi>>,
}

impl Consumer {
    async fn init(&self) -> anyhow::Result<()> {
        let mut names: Vec<&str> = self.all_named.iter().map(|api| api.label()).collect();
        names.sort_unstable();
        record(
            "consumer",
            format!(
                "{}|{}|{}",
                self.unique.label(),
                self.named_beta.label(),
                names.join(",")
            ),
        );
        Ok(())
    }

    async fn destroy(self) -> anyhow::Result<()> {
        record("destroy.consumer", "ok");
        Ok(())
    }
}

struct ProviderReport {
    summary: String,
}

struct SingleNamed;
struct MultiNamed {
    id: &'static str,
}
struct MissingType;
struct SameShortNameType;

#[provider(name = "single_custom")]
fn build_single_named() -> SingleNamed {
    SingleNamed
}

#[provider(name = "multi_one")]
fn build_multi_one() -> MultiNamed {
    MultiNamed { id: "one" }
}

#[provider(name = "multi_two")]
fn build_multi_two() -> MultiNamed {
    MultiNamed { id: "two" }
}

// 另一个类型的实例占用 MultiNamed 的短名，按类型查询时不应误判为默认名命中
#[provider(name = "MultiNamed")]
fn build_same_short_name_type() -> SameShortNameType {
    SameShortNameType
}

#[provider]
async fn build_provider_report(
    unique: Arc<dyn UniqueApi>,
    #[inject(name = "Alpha")] named_alpha: Arc<dyn NamedApi>,
    all_named: Vec<Arc<dyn NamedApi>>,
) -> anyhow::Result<ProviderReport> {
    let mut names: Vec<&str> = all_named.iter().map(|api| api.label()).collect();
    names.sort_unstable();
    Ok(ProviderReport {
        summary: format!(
            "{}|{}|{}",
            unique.label(),
            named_alpha.label(),
            names.join(",")
        ),
    })
}

#[test]
fn trait_injection_safe_erasure_queries_and_identity() {
    Application::new()
        .add_startup_hook(|ctx| {
            let container = ctx.container().clone();
            async move {
                let unique = container.get_component_by_trait::<dyn UniqueApi>()?;
                record("query.unique", unique.label());

                let named_alpha =
                    container.get_component_by_trait_and_name::<dyn NamedApi>("Alpha")?;
                let named_alpha_again =
                    container.get_component_by_trait_and_name::<dyn NamedApi>("Alpha")?;
                record(
                    "query.same_arc",
                    Arc::ptr_eq(&named_alpha, &named_alpha_again).to_string(),
                );
                record("query.named_alpha", named_alpha.label());

                let mut all_named: Vec<&str> = container
                    .get_components_by_trait::<dyn NamedApi>()?
                    .iter()
                    .map(|api| api.label())
                    .collect();
                all_named.sort_unstable();
                record("query.all_named", all_named.join(","));

                let tag_alpha = container.get_component_by_trait::<dyn TagApi>()?;
                record("query.tag_alpha", tag_alpha.tag());

                let concrete_alpha = container.get_component::<Alpha>()?;
                let alpha_list = container.get_component_by_type::<Alpha>()?;
                record(
                    "query.alpha_by_type",
                    format!(
                        "{}:{}",
                        alpha_list.len(),
                        alpha_list.first().is_some_and(|alpha| {
                            std::ptr::addr_eq(Arc::as_ptr(alpha), Arc::as_ptr(&concrete_alpha))
                        })
                    ),
                );

                let single_named = container.get_component::<SingleNamed>()?;
                let single_list = container.get_component_by_type::<SingleNamed>()?;
                record(
                    "query.single_named",
                    format!(
                        "{}:{}",
                        std::ptr::addr_eq(Arc::as_ptr(&single_named), Arc::as_ptr(&single_list[0])),
                        single_list.len()
                    ),
                );

                let multi_list = container.get_component_by_type::<MultiNamed>()?;
                let mut multi_ids: Vec<&str> = multi_list.iter().map(|item| item.id).collect();
                multi_ids.sort_unstable();
                record(
                    "query.multi_by_type",
                    format!("{}:{}", multi_list.len(), multi_ids.join(",")),
                );
                record(
                    "error.ambiguous_concrete",
                    matches!(
                        container.get_component::<MultiNamed>(),
                        Err(ComponentError::AmbiguousComponent { .. })
                    )
                    .to_string(),
                );
                record(
                    "error.not_found_concrete",
                    matches!(
                        container.get_component::<MissingType>(),
                        Err(ComponentError::NotFound { .. })
                    )
                    .to_string(),
                );
                record(
                    "query.missing_by_type",
                    container
                        .get_component_by_type::<MissingType>()?
                        .is_empty()
                        .to_string(),
                );

                let same_instance =
                    std::ptr::addr_eq(Arc::as_ptr(&unique), Arc::as_ptr(&concrete_alpha))
                        && std::ptr::addr_eq(
                            Arc::as_ptr(&named_alpha),
                            Arc::as_ptr(&concrete_alpha),
                        )
                        && std::ptr::addr_eq(Arc::as_ptr(&tag_alpha), Arc::as_ptr(&concrete_alpha));
                record("query.identity", same_instance.to_string());

                let report = container.get_component::<ProviderReport>()?;
                record("provider", report.summary.clone());

                let missing = matches!(
                    container.get_component_by_trait::<dyn MissingApi>(),
                    Err(ComponentError::TraitImplNotFound { .. })
                );
                record("error.missing", missing.to_string());

                let ambiguous = matches!(
                    container.get_component_by_trait::<dyn AmbiguousApi>(),
                    Err(ComponentError::AmbiguousTraitImpl { .. })
                );
                record("error.ambiguous", ambiguous.to_string());

                Ok(())
            }
        })
        .set_main_loop_hook(drop)
        .run();

    let observed = OBSERVED.lock().unwrap();
    let get = |key: &str| {
        observed
            .get(key)
            .map(String::as_str)
            .unwrap_or_else(|| panic!("缺少观测项 {key}: {observed:?}"))
    };

    assert_eq!(get("consumer"), "unique-alpha|beta|alpha,beta");
    assert_eq!(get("provider"), "unique-alpha|alpha|alpha,beta");
    assert_eq!(get("query.unique"), "unique-alpha");
    assert_eq!(get("query.same_arc"), "true");
    assert_eq!(get("query.named_alpha"), "alpha");
    assert_eq!(get("query.all_named"), "alpha,beta");
    assert_eq!(get("query.tag_alpha"), "tag-alpha");
    assert_eq!(get("query.identity"), "true");
    assert_eq!(get("query.alpha_by_type"), "1:true");
    assert_eq!(get("query.single_named"), "true:1");
    assert_eq!(get("query.multi_by_type"), "2:one,two");
    assert_eq!(get("error.ambiguous_concrete"), "true");
    assert_eq!(get("error.not_found_concrete"), "true");
    assert_eq!(get("query.missing_by_type"), "true");
    assert_eq!(get("error.missing"), "true");
    assert_eq!(get("error.ambiguous"), "true");
    assert_eq!(get("destroy.consumer"), "ok");
    assert_eq!(get("destroy.alpha"), "ok");
    assert_eq!(get("destroy.beta"), "ok");
}
