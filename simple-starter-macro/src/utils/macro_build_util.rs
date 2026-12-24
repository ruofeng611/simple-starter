use quote::{ToTokens, quote};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{
    Attribute, FnArg, GenericArgument, GenericParam, Ident, LitStr, Meta, Pat, PathArguments,
    ReturnType, Signature, Token, Type, TypeTraitObject,
};

/// Extracts the "short type name" (the last segment of the path) from a type AST.
///
/// # Purpose
/// Used by the dependency injection system to generate a unique dependency identifier from a
/// type name.
/// For example: `std::sync::Arc<MyService>` -> `"MyService"`.
///
/// ---
///
/// 从 Type AST 中提取"短类型名"（即路径的最后一段）。
///
/// # 用途
/// 用于依赖注入系统中，根据类型名称生成唯一的依赖标识符。
/// 例如：`std::sync::Arc<MyService>` -> `"MyService"`。
pub(crate) fn get_short_type_name_from_type(ty: &Type) -> String {
    if let Type::Path(type_path) = ty
        && let Some(segment) = type_path.path.segments.last()
    {
        return segment.ident.to_string();
    }
    if let Type::TraitObject(trait_obj) = ty
        && let Some(syn::TypeParamBound::Trait(trait_bound)) = trait_obj.bounds.first()
        && let Some(segment) = trait_bound.path.segments.last()
    {
        return segment.ident.to_string();
    }
    // 回退策略：对于无法解析的复杂类型，直接转换为字符串表示
    ty.to_token_stream().to_string()
}

/// Checks whether a type is `Arc<T>` and extracts the inner `T`.
///
/// # Purpose
/// The dependency injection system requires every shared component to be wrapped in `Arc`.
/// This function validates a field type and obtains the real inner type.
///
/// # Returns
/// - `Some(&Type)`: the inner `T` when the type is `Arc<T>`.
/// - `None`: the type is not an `Arc`.
///
/// ---
///
/// 检查类型是否为 `Arc<T>` 并提取其中的 `T`。
///
/// # 用途
/// 依赖注入系统要求所有共享组件必须包裹在 `Arc` 中。
/// 此函数用于验证字段类型并获取内部真实类型。
///
/// # 返回值
/// - `Some(&Type)`: 如果是 `Arc<T>`，返回 `T`。
/// - `None`: 如果不是 `Arc` 类型。
pub(crate) fn get_arc_inner_type(ty: &Type) -> Option<&Type> {
    if let Type::Path(type_path) = ty
        && let Some(segment) = type_path.path.segments.last()
    {
        // 检查类型名是否为 "Arc"
        if segment.ident == "Arc" {
            // 解析尖括号参数 <T>
            if let PathArguments::AngleBracketed(args) = &segment.arguments
                && let Some(GenericArgument::Type(inner_ty)) = args.args.first()
            {
                return Some(inner_ty);
            }
        }
    }
    None
}

/// Explicit binding marker declared on a component field or provider parameter.
///
/// ---
///
/// 组件字段或 provider 参数上显式声明的绑定方式。
pub(crate) enum ExplicitBinding {
    None,
    Container { name: Option<String> },
    Config { path: String },
}

/// Binding behavior used when no explicit marker is present.
///
/// ---
///
/// 未显式声明绑定标记时的默认行为。
#[derive(Clone, Copy)]
pub(crate) enum ImplicitBinding {
    Container,
    Default,
}

/// Resolved binding plan for one component field or provider parameter.
///
/// `retrieval` references the generated `container` / `_config` locals and evaluates to the
/// field or parameter value.
///
/// ---
///
/// 单个组件字段或 provider 参数的绑定方案。
///
/// `retrieval` 引用生成代码中的 `container` / `_config` 局部变量，求值得到字段或参数值。
pub(crate) struct ResolvedBinding {
    pub(crate) dependency_name: Option<String>,
    pub(crate) trait_dependency: Option<proc_macro2::TokenStream>,
    pub(crate) type_dependency: Option<proc_macro2::TokenStream>,
    pub(crate) retrieval: proc_macro2::TokenStream,
}

/// Parses and strips explicit binding markers from a field or parameter.
///
/// Supported forms:
/// - `#[inject]`, `#[inject("name")]`, `#[inject(name = "name")]`
/// - `#[value("config.path")]`, `#[value(path = "config.path")]`
///
/// At most one binding attribute is allowed per target; combining `#[inject]` and `#[value]`
/// or repeating either is an error.
///
/// ---
///
/// 解析并移除字段或参数上的显式绑定标记。
///
/// 支持格式：
/// - `#[inject]`、`#[inject("name")]`、`#[inject(name = "name")]`
/// - `#[value("config.path")]`、`#[value(path = "config.path")]`
///
/// 同一目标最多只能有一个绑定属性；同时使用 `#[inject]` 与 `#[value]` 或重复标记都会报错。
pub(crate) fn parse_and_strip_binding_attrs(
    attrs: &mut Vec<Attribute>,
    target: &str,
) -> syn::Result<ExplicitBinding> {
    let mut binding = ExplicitBinding::None;
    let mut indices_to_remove = Vec::new();

    for (i, attr) in attrs.iter().enumerate() {
        if attr_path_ends_with(attr, "inject") {
            indices_to_remove.push(i);
            let parsed = parse_inject_attr(attr)?;
            if !matches!(binding, ExplicitBinding::None) {
                return Err(conflicting_binding_error(attr, target));
            }
            binding = ExplicitBinding::Container { name: parsed };
        } else if attr_path_ends_with(attr, "value") {
            indices_to_remove.push(i);
            let parsed = parse_value_attr(attr)?;
            if !matches!(binding, ExplicitBinding::None) {
                return Err(conflicting_binding_error(attr, target));
            }
            binding = ExplicitBinding::Config { path: parsed };
        }
    }

    // 必须倒序移除，防止索引偏移导致移除错误的属性
    for i in indices_to_remove.into_iter().rev() {
        attrs.remove(i);
    }

    Ok(binding)
}

fn conflicting_binding_error(attr: &Attribute, target: &str) -> syn::Error {
    syn::Error::new_spanned(
        attr,
        format!(
            "duplicate or conflicting binding attribute on {target}; use only one of #[inject] or #[value]"
        ),
    )
}

fn parse_inject_attr(attr: &Attribute) -> syn::Result<Option<String>> {
    match &attr.meta {
        Meta::Path(_) => Ok(None),
        Meta::List(meta) => meta.parse_args_with(|input: ParseStream| -> syn::Result<Option<String>> {
            if input.is_empty() {
                return Ok(None);
            }

            // 情况 A: 直接字符串 #[inject("foo")]
            if input.peek(LitStr) {
                let lit: LitStr = input.parse()?;
                if !input.is_empty() {
                    return Err(input.error("unexpected tokens after inject name"));
                }
                return Ok(Some(lit.value()));
            }

            // 情况 B: 键值对 #[inject(name="foo")]
            if input.peek(Ident) {
                let key: Ident = input.parse()?;
                if key != "name" {
                    return Err(syn::Error::new(
                        key.span(),
                        format!("unsupported #[inject] property `{key}`; expected `name`"),
                    ));
                }
                let _: Token![=] = input.parse()?;
                let value: LitStr = input.parse()?;
                if !input.is_empty() {
                    return Err(input.error("unexpected tokens after inject name"));
                }
                return Ok(Some(value.value()));
            }

            Err(input.error(
                "invalid #[inject] attribute; expected `#[inject]`, `#[inject(\"name\")]`, or `#[inject(name = \"name\")]`",
            ))
        }),
        Meta::NameValue(_) => Err(syn::Error::new_spanned(
            attr,
            "invalid #[inject] attribute; expected `#[inject]`, `#[inject(\"name\")]`, or `#[inject(name = \"name\")]`",
        )),
    }
}

fn parse_value_attr(attr: &Attribute) -> syn::Result<String> {
    if !matches!(attr.meta, Meta::List(_)) {
        return Err(syn::Error::new_spanned(
            attr,
            "invalid #[value] attribute; expected `#[value(\"config.path\")]` or `#[value(path = \"config.path\")]`",
        ));
    }

    let path = if let Ok(lit) = attr.parse_args::<LitStr>() {
        lit.value()
    } else {
        let mut parsed_path = None;
        attr.parse_nested_meta(|meta| {
            if meta.path.is_ident("path") {
                let value: LitStr = meta.value()?.parse()?;
                parsed_path = Some(value.value());
                Ok(())
            } else {
                Err(meta.error("unsupported #[value] property; expected `path`"))
            }
        })?;
        parsed_path.ok_or_else(|| {
            syn::Error::new_spanned(
                attr,
                "missing `path` argument in #[value]; expected `#[value(\"config.path\")]`",
            )
        })?
    };

    if path.trim().is_empty() {
        return Err(syn::Error::new_spanned(
            attr,
            "configuration path in #[value] must not be empty",
        ));
    }

    Ok(path)
}

/// Resolves one binding target against its explicit marker and implicit default.
///
/// ---
///
/// 根据显式标记与默认策略解析单个绑定目标。
pub(crate) fn resolve_binding(
    explicit: ExplicitBinding,
    implicit: ImplicitBinding,
    ty: &Type,
    target: &str,
) -> syn::Result<ResolvedBinding> {
    match explicit {
        ExplicitBinding::Config { path } => Ok(ResolvedBinding {
            dependency_name: None,
            trait_dependency: None,
            type_dependency: None,
            retrieval: quote! {
                ::simple_starter_core::get_config_to_struct::<#ty>(_config, #path)?
            },
        }),
        ExplicitBinding::Container { name } => resolve_injection(ty, name, target),
        ExplicitBinding::None => match implicit {
            ImplicitBinding::Container => resolve_injection(ty, None, target),
            ImplicitBinding::Default => Ok(ResolvedBinding {
                dependency_name: None,
                trait_dependency: None,
                type_dependency: None,
                retrieval: quote! { Default::default() },
            }),
        },
    }
}

/// Resolves how a single injection target is fetched from the container.
///
/// `target` is used only in error messages to describe the target (e.g. `field 'db'` or
/// `provider argument`).
///
/// ---
///
/// 解析单个注入目标从容器获取的方式。
///
/// `target` 仅用于错误消息中描述目标（如 `field 'db'` 或 `provider argument`）。
fn resolve_injection(
    ty: &Type,
    inject_name: Option<String>,
    target: &str,
) -> syn::Result<ResolvedBinding> {
    if is_vec_arc_dyn_trait(ty) {
        // Vec<Arc<dyn Trait>> → 收集所有实现，无法按名收窄
        if inject_name.is_some() {
            return Err(syn::Error::new(
                ty.span(),
                format!(
                    "#[inject(name = ...)] is not supported on {target}: Vec<Arc<dyn Trait>> collects all implementations and cannot be narrowed by name"
                ),
            ));
        }
        let trait_obj = get_dyn_trait_in_vec_arc(ty).expect("checked Vec<Arc<dyn Trait>>");
        let trait_type = trait_object_to_type(trait_obj);
        return Ok(ResolvedBinding {
            dependency_name: None,
            trait_dependency: Some(quote! { ::std::any::TypeId::of::<#trait_type>() }),
            type_dependency: None,
            retrieval: quote! { container.get_components_by_trait::<#trait_type>()? },
        });
    }

    if is_arc_dyn_trait(ty) {
        // Arc<dyn Trait> → 按 trait 获取唯一实现，或按名称精确获取
        let trait_obj = get_dyn_trait_in_arc(ty).expect("checked Arc<dyn Trait>");
        let trait_type = trait_object_to_type(trait_obj);
        if let Some(name) = inject_name {
            // 按名称注入：依赖明确，直接加名称即可，
            // 不需要 trait TypeId 依赖（避免对其他无关实现建立虚假依赖边）
            return Ok(ResolvedBinding {
                dependency_name: Some(name.clone()),
                trait_dependency: None,
                type_dependency: None,
                retrieval: quote! { container.get_component_by_trait_and_name::<#trait_type>(#name)? },
            });
        }
        return Ok(ResolvedBinding {
            dependency_name: None,
            trait_dependency: Some(quote! { ::std::any::TypeId::of::<#trait_type>() }),
            type_dependency: None,
            retrieval: quote! { container.get_component_by_trait::<#trait_type>()? },
        });
    }

    // 普通类型 Arc<T>
    let Some(inner_type) = get_arc_inner_type(ty) else {
        return Err(syn::Error::new(
            ty.span(),
            format!(
                "{target} must be of type Arc<T>, Arc<dyn Trait>, or Vec<Arc<dyn Trait>>; for configuration values use #[value(\"config.path\")]"
            ),
        ));
    };
    if let Some(name) = inject_name {
        Ok(ResolvedBinding {
            dependency_name: Some(name.clone()),
            trait_dependency: None,
            type_dependency: None,
            retrieval: quote! { container.get_component_by_name::<#inner_type>(#name)? },
        })
    } else {
        Ok(ResolvedBinding {
            dependency_name: None,
            trait_dependency: None,
            type_dependency: Some(quote! { ::std::any::TypeId::of::<#inner_type>() }),
            retrieval: quote! { container.get_component::<#inner_type>()? },
        })
    }
}

/// Parses the path argument of a mapping macro.
/// Supports `#[get_mapping("/path")]` or `#[get_mapping(path = "/path")]`.
///
/// ---
///
/// 解析 mapping 宏的路径参数。
/// 支持 `#[get_mapping("/path")]` 或 `#[get_mapping(path = "/path")]`。
pub(crate) fn parse_mapping_path(attr: &Attribute) -> syn::Result<String> {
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
                } else {
                    Err(meta.error("unsupported property; expected `path`"))
                }
            })?;
        }
        _ => {
            return Err(syn::Error::new_spanned(
                attr,
                "expected #[get_mapping(\"/path\")] or #[get_mapping(path = \"/path\")]",
            ));
        }
    }

    path.ok_or_else(|| {
        syn::Error::new_spanned(attr, "missing `path` argument in mapping attribute")
    })
}

/// Combines a base path with a method path.
///
/// Used by the `rest_controller` and `security_controller` macros to join the full route path.
///
/// ---
///
/// 组合基础路径和方法路径。
///
/// 用于 `rest_controller` 和 `security_controller` 宏中拼接完整路由路径。
pub(crate) fn combine_paths(base: &str, method: &str) -> String {
    let base = base.trim_matches('/');
    let method = method.trim_matches('/');

    if base.is_empty() && method.is_empty() {
        "/".to_string()
    } else if base.is_empty() {
        format!("/{}", method)
    } else if method.is_empty() {
        format!("/{}", base)
    } else {
        format!("/{}/{}", base, method)
    }
}

// =============================================================================
// Trait Object 注入相关的类型检测工具
// =============================================================================

/// Extracts the dyn trait object from a type (for example, extracts `dyn MyTrait` from
/// `Arc<dyn MyTrait>`).
/// This function peels the inner `dyn Trait` out of the outer `Arc<...>`.
///
/// Returns: a type reference to the inner trait object
///
/// ---
///
/// 从类型中提取 dyn trait 对象（例如从 `Arc<dyn MyTrait>` 中提取 `dyn MyTrait`）。
/// 该函数尝试从外层的 `Arc<...>` 中剥离出内部的 `dyn Trait`。
///
/// 返回: 内部 trait object 的类型引用
pub(crate) fn get_dyn_trait_in_arc(ty: &Type) -> Option<&TypeTraitObject> {
    // 解包 Arc<...>
    if let Type::Path(type_path) = ty
        && let Some(segment) = type_path.path.segments.last()
        && segment.ident == "Arc"
        && let PathArguments::AngleBracketed(args) = &segment.arguments
        && let Some(GenericArgument::Type(inner_ty)) = args.args.first()
        && let Type::TraitObject(trait_obj) = inner_ty
    {
        return Some(trait_obj);
    }
    None
}

/// Checks whether a type has the form `Arc<dyn Trait>`.
///
/// ---
///
/// 检测类型是否为 `Arc<dyn Trait>` 形式
pub(crate) fn is_arc_dyn_trait(ty: &Type) -> bool {
    get_dyn_trait_in_arc(ty).is_some()
}

/// Checks whether a type has the form `Vec<Arc<dyn Trait>>` and extracts the inner `dyn Trait`.
///
/// Returns: a type reference to the inner trait object
///
/// ---
///
/// 检测类型是否为 `Vec<Arc<dyn Trait>>` 形式，并提取内部的 `dyn Trait`
///
/// 返回: 内部 trait object 的类型引用
pub(crate) fn get_dyn_trait_in_vec_arc(ty: &Type) -> Option<&TypeTraitObject> {
    // 解包 Vec<...>
    if let Type::Path(type_path) = ty
        && let Some(segment) = type_path.path.segments.last()
        && segment.ident == "Vec"
        && let PathArguments::AngleBracketed(args) = &segment.arguments
        && let Some(GenericArgument::Type(inner_ty)) = args.args.first()
    {
        // 再解包 Arc<dyn Trait>
        return get_dyn_trait_in_arc(inner_ty);
    }
    None
}

/// Checks whether a type has the form `Vec<Arc<dyn Trait>>`.
///
/// ---
///
/// 检测类型是否为 `Vec<Arc<dyn Trait>>` 形式
pub(crate) fn is_vec_arc_dyn_trait(ty: &Type) -> bool {
    get_dyn_trait_in_vec_arc(ty).is_some()
}

/// Converts a `TypeTraitObject` back into a `Type` (for turbofish in code generation).
///
/// ---
///
/// 将 `TypeTraitObject` 转回 `Type`（用于代码生成中的 turbofish）
pub(crate) fn trait_object_to_type(trait_obj: &TypeTraitObject) -> Type {
    Type::TraitObject(trait_obj.clone())
}

/// Tries to extract T from `Result<T, E>` or `anyhow::Result<T>`.
///
/// Logic:
/// 1. Check whether the type is a Path type.
/// 2. Check whether the last segment is "Result".
/// 3. Take the first generic argument inside the angle brackets as the type.
///
/// Reused by the `#[provider]` / `#[primary]` macros to resolve the component type in a
/// function return value.
///
/// ---
///
/// 尝试从 `Result<T, E>` 或 `anyhow::Result<T>` 中提取 T
///
/// 逻辑：
/// 1. 检查是否为 Path 类型。
/// 2. 检查最后一个段是否为 "Result"。
/// 3. 获取尖括号内的第一个泛型参数作为类型。
///
/// 供 `#[provider]` / `#[primary]` 宏复用，解析函数返回值中的组件类型。
pub(crate) fn get_result_inner_type(ty: &Type) -> Option<&Type> {
    if let Type::Path(type_path) = ty
        && let Some(segment) = type_path.path.segments.last()
        && segment.ident == "Result"
        && let PathArguments::AngleBracketed(args) = &segment.arguments
    {
        // Result<T> 或 Result<T, E>，我们只需要第一个参数 T
        if let Some(GenericArgument::Type(inner_ty)) = args.args.first() {
            return Some(inner_ty);
        }
    }
    None
}

/// Determines whether a type is the unit type `()`.
///
/// # Purpose
/// Validates the return type of a method or function: an explicitly written `()` and an omitted
/// return type are semantically identical, so both must be covered by the same check.
///
/// ---
///
/// 判断类型是否为单元类型 `()`
///
/// # 用途
/// 校验方法或函数的返回类型：显式写出的 `()` 与省略返回类型语义一致，
/// 两者都应被同一判定覆盖。
pub(crate) fn is_unit_type(ty: &Type) -> bool {
    matches!(ty, Type::Tuple(tuple) if tuple.elems.is_empty())
}

/// Checks whether an attribute path's last segment equals the given name.
pub(crate) fn attr_path_ends_with(attr: &Attribute, name: &str) -> bool {
    attr.path()
        .segments
        .last()
        .is_some_and(|segment| segment.ident == name)
}

/// Extracts the last path segment ident; rejects generic arguments.
pub(crate) fn get_last_path_ident(path: &syn::Path) -> syn::Result<Ident> {
    let segment = path
        .segments
        .last()
        .ok_or_else(|| syn::Error::new(path.span(), "expected a named type or trait"))?;
    if !matches!(segment.arguments, PathArguments::None) {
        return Err(syn::Error::new(
            segment.arguments.span(),
            "generic traits or types are not supported here",
        ));
    }
    Ok(segment.ident.clone())
}

/// Extracts the last path segment ident from a type; rejects non-path types.
pub(crate) fn get_type_last_ident(ty: &Type) -> syn::Result<Ident> {
    match ty {
        Type::Path(path) if path.qself.is_none() => get_last_path_ident(&path.path),
        _ => Err(syn::Error::new(
            ty.span(),
            "expected a plain path type (no references, tuples or generics)",
        )),
    }
}

/// Collects simple argument identifiers and their types from a method signature.
pub(crate) fn collect_simple_arguments(signature: &Signature) -> syn::Result<Vec<(Ident, Type)>> {
    let mut args = Vec::new();
    for input in &signature.inputs {
        if let FnArg::Typed(pat_type) = input {
            match &*pat_type.pat {
                Pat::Ident(pat_ident) if pat_ident.subpat.is_none() => {
                    args.push((pat_ident.ident.clone(), (*pat_type.ty).clone()));
                }
                other => {
                    return Err(syn::Error::new(
                        other.span(),
                        "only simple identifier arguments are supported (no destructuring patterns)",
                    ));
                }
            }
        }
    }
    Ok(args)
}

/// Builds the turbofish for a generic method (empty when it has no type/const params).
pub(crate) fn turbofish_for_method(signature: &Signature) -> proc_macro2::TokenStream {
    let args: Vec<proc_macro2::TokenStream> = signature
        .generics
        .params
        .iter()
        .filter_map(|param| match param {
            GenericParam::Type(param) => {
                let ident = &param.ident;
                Some(quote! { #ident })
            }
            GenericParam::Const(param) => {
                let ident = &param.ident;
                Some(quote! { #ident })
            }
            GenericParam::Lifetime(_) => None,
        })
        .collect();

    if args.is_empty() {
        quote! {}
    } else {
        quote! { ::<#(#args),*> }
    }
}

/// Returns whether the return type is written as `Result<...>`.
pub(crate) fn returns_result(output: &ReturnType) -> bool {
    match output {
        ReturnType::Type(_, ty) => match &**ty {
            Type::Path(path) => path
                .path
                .segments
                .last()
                .is_some_and(|segment| segment.ident == "Result"),
            _ => false,
        },
        ReturnType::Default => false,
    }
}
