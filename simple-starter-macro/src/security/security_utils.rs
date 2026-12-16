use crate::utils::macro_build_util::{attr_path_ends_with, parse_mapping_path};
use syn::{LitStr, Meta};

// =============================================================================
// SecurityResourceArgs（用于 #[security_resource] 方法标记）
// =============================================================================

pub(crate) struct SecurityResourceArgs {
    pub(crate) resource_id: Option<String>,
    pub(crate) resource_name: Option<String>,
}

impl SecurityResourceArgs {
    pub(crate) fn parse_from_attr(attr: &syn::Attribute) -> syn::Result<Self> {
        let mut resource_id = None;
        let mut resource_name = None;

        match &attr.meta {
            Meta::Path(_) => {}
            Meta::List(_) => {
                attr.parse_nested_meta(|meta| {
                    if meta.path.is_ident("resource_id") {
                        let value: LitStr = meta.value()?.parse()?;
                        resource_id = Some(value.value());
                        Ok(())
                    } else if meta.path.is_ident("resource_name") {
                        let value: LitStr = meta.value()?.parse()?;
                        resource_name = Some(value.value());
                        Ok(())
                    } else {
                        Err(meta.error(
                            "unsupported property; expected `resource_id` or `resource_name`",
                        ))
                    }
                })?;
            }
            Meta::NameValue(_) => {
                return Err(syn::Error::new_spanned(
                    attr,
                    "expected `#[security_resource]` or `#[security_resource(...)]`",
                ));
            }
        }

        Ok(Self {
            resource_id,
            resource_name,
        })
    }
}

// =============================================================================
// 工具函数
// =============================================================================

/// Finds `#[security_resource(...)]` among the method attributes and parses its arguments.
///
/// ---
///
/// 从方法属性中查找 `#[security_resource(...)]` 并解析参数。
pub(crate) fn find_security_resource_attr(
    attrs: &[syn::Attribute],
) -> syn::Result<Option<SecurityResourceArgs>> {
    for attr in attrs {
        if attr_path_ends_with(attr, "security_resource") {
            return SecurityResourceArgs::parse_from_attr(attr).map(Some);
        }
    }
    Ok(None)
}

/// Returns the HTTP method for a route attribute (`#[get]` / `#[post]` / `#[put]` / `#[delete]`).
///
/// ---
///
/// 返回路由属性对应的 HTTP 方法（`#[get]` / `#[post]` / `#[put]` / `#[delete]`）。
fn route_attr_method(attr: &syn::Attribute) -> Option<&'static str> {
    if attr_path_ends_with(attr, "get") {
        Some("GET")
    } else if attr_path_ends_with(attr, "post") {
        Some("POST")
    } else if attr_path_ends_with(attr, "put") {
        Some("PUT")
    } else if attr_path_ends_with(attr, "delete") {
        Some("DELETE")
    } else {
        None
    }
}

/// Returns the HTTP method for a mapping attribute (`#[get_mapping]` and friends).
///
/// ---
///
/// 返回 mapping 属性对应的 HTTP 方法（`#[get_mapping]` 等）。
fn mapping_attr_method(attr: &syn::Attribute) -> Option<&'static str> {
    if attr_path_ends_with(attr, "get_mapping") {
        Some("GET")
    } else if attr_path_ends_with(attr, "post_mapping") {
        Some("POST")
    } else if attr_path_ends_with(attr, "put_mapping") {
        Some("PUT")
    } else if attr_path_ends_with(attr, "delete_mapping") {
        Some("DELETE")
    } else {
        None
    }
}

/// Extracts `(HTTP_METHOD, path)` of get/post/put/delete from the function attributes.
///
/// ---
///
/// 从函数属性中提取 get/post/put/delete 的 `(HTTP_METHOD, 路径)`。
pub(crate) fn extract_route_info_from_fn_attrs(
    attrs: &[syn::Attribute],
) -> syn::Result<Option<(&'static str, String)>> {
    for attr in attrs {
        if let Some(method) = route_attr_method(attr) {
            return Ok(Some((method, parse_route_macro_path(attr)?)));
        }
    }
    Ok(None)
}

/// Parses the path in `#[get("/path")]` or `#[get(path = "/path")]`.
///
/// ---
///
/// 解析 `#[get("/path")]` 或 `#[get(path = "/path")]` 中的路径。
pub(crate) fn parse_route_macro_path(attr: &syn::Attribute) -> syn::Result<String> {
    if let Ok(lit) = attr.parse_args::<LitStr>() {
        return Ok(lit.value());
    }

    let mut path = None;
    match &attr.meta {
        Meta::List(_) => {
            attr.parse_nested_meta(|meta| {
                if meta.path.is_ident("path") {
                    let value: LitStr = meta.value()?.parse()?;
                    path = Some(value.value());
                    Ok(())
                } else if meta.path.is_ident("state") {
                    // `state` 属于路由宏自身参数，这里仅校验语法并忽略
                    let _: syn::Expr = meta.value()?.parse()?;
                    Ok(())
                } else {
                    Err(meta.error("unsupported property; expected `path` or `state`"))
                }
            })?;
        }
        _ => {
            return Err(syn::Error::new_spanned(
                attr,
                "expected #[get(\"/path\")] or #[get(path = \"/path\")]",
            ));
        }
    }

    path.ok_or_else(|| syn::Error::new_spanned(attr, "missing `path` argument"))
}

/// Finds a mapping attribute and returns `(HTTP_METHOD, path)`.
///
/// ---
///
/// 查找 mapping 属性并返回 `(HTTP_METHOD, path)`。
pub(crate) fn find_mapping_attr(
    attrs: &[syn::Attribute],
) -> syn::Result<Option<(&'static str, String)>> {
    let mut found: Option<(&'static str, &syn::Attribute)> = None;
    for attr in attrs {
        if let Some(method) = mapping_attr_method(attr) {
            if let Some((_, first)) = found {
                let mut err = syn::Error::new_spanned(
                    attr,
                    "only one mapping attribute is allowed per method",
                );
                err.combine(syn::Error::new_spanned(
                    first,
                    "first mapping attribute is here",
                ));
                return Err(err);
            }
            found = Some((method, attr));
        }
    }

    match found {
        Some((method, attr)) => Ok(Some((method, parse_mapping_path(attr)?))),
        None => Ok(None),
    }
}

/// Extracts the base_path of rest_controller.
///
/// ---
///
/// 提取 rest_controller 的 base_path。
pub(crate) fn extract_rest_controller_path(attrs: &[syn::Attribute]) -> syn::Result<String> {
    for attr in attrs {
        if attr_path_ends_with(attr, "rest_controller") {
            return match &attr.meta {
                Meta::Path(_) => Ok(String::new()),
                Meta::List(_) => match attr.parse_args::<LitStr>() {
                    Ok(lit) => Ok(lit.value()),
                    Err(_) => Err(syn::Error::new_spanned(
                        attr,
                        "#[rest_controller] expects a string literal path, e.g., #[rest_controller(\"/api\")]",
                    )),
                },
                Meta::NameValue(_) => Err(syn::Error::new_spanned(
                    attr,
                    "#[rest_controller] expects a string literal path, e.g., #[rest_controller(\"/api\")]",
                )),
            };
        }
    }
    Ok(String::new())
}

/// Extracts the controller name from the `impl` self type.
///
/// ---
///
/// 从 impl self_ty 提取 controller 名称。
pub(crate) fn extract_controller_name(ty: &syn::Type) -> String {
    if let syn::Type::Path(type_path) = ty
        && let Some(segment) = type_path.path.segments.last()
    {
        return segment.ident.to_string();
    }
    "Controller".to_string()
}
