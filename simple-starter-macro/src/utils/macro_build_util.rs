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

/// Parses and removes the `#[inject]` attribute on a field or parameter.
///
/// # Supported forms
/// - `#[inject]`: inject by type
/// - `#[inject("name")]`: inject by name (shorthand)
/// - `#[inject(name = "name")]`: inject by name (key-value pair)
///
/// # Returns
/// - `bool`: whether the `#[inject]` attribute is present.
/// - `Option<String>`: the specified injection name, if any.
///
/// ---
///
/// 解析并移除字段或参数上的 `#[inject]` 属性。
///
/// # 支持格式
/// - `#[inject]`: 按类型注入
/// - `#[inject("name")]`: 按名称注入（简写）
/// - `#[inject(name = "name")]`: 按名称注入（键值对）
///
/// # 返回值
/// - `bool`: 是否存在 `#[inject]` 属性。
/// - `Option<String>`: 指定的注入名称（如果有）。
pub(crate) fn parse_and_strip_inject(attrs: &mut Vec<Attribute>) -> (bool, Option<String>) {
    let mut is_injected = false;
    let mut inject_name = None;
    let mut indices_to_remove = Vec::new();

    // 1. 遍历属性寻找 #[inject]
    for (i, attr) in attrs.iter().enumerate() {
        if attr.path().is_ident("inject") {
            is_injected = true;
            indices_to_remove.push(i);

            // 解析属性内容
            if let Meta::List(meta) = &attr.meta {
                let _ = meta.parse_args_with(|input: ParseStream| {
                    if input.is_empty() {
                        return Ok(());
                    }

                    // 情况 A: 直接字符串 #[inject("foo")]
                    if let Ok(lit) = input.parse::<LitStr>() {
                        inject_name = Some(lit.value());
                        return Ok(());
                    }

                    // 情况 B: 键值对 #[inject(name="foo")]
                    if input.peek(Ident) {
                        let key: Ident = input.parse()?;
                        if key == "name" {
                            let _: Token![=] = input.parse()?;
                            let value: LitStr = input.parse()?;
                            inject_name = Some(value.value());
                            return Ok(());
                        }
                    }

                    Ok(())
                });
            }
        }
    }

    // 2. 移除 #[inject] 属性
    // 必须倒序移除，以防止索引偏移导致移除错误的属性
    for i in indices_to_remove.into_iter().rev() {
        attrs.remove(i);
    }

    (is_injected, inject_name)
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
