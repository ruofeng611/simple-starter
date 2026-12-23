use crate::utils::macro_build_util::{attr_path_ends_with, combine_paths, parse_mapping_path};
use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::quote;
use syn::{Ident, ImplItem, ItemImpl, LitStr, parse_macro_input};

/// Implements the core logic of the `#[rest_controller]` macro.
///
/// # Behavior
/// 1. Parse the base path argument (such as `#[rest_controller("/api")]`).
/// 2. Scan every method in the impl block and detect routing macros such as `#[get_mapping]` and `#[post_mapping]` (they only act as markers and are not removed).
/// 3. For methods marked by a mapping macro:
///    - Rewrite extractor parameters of the original method to their inner patterns/types (for example, `Path(id): Path<i64>` → `id: i64`, and nested tuple destructuring such as `Path((a, b)): Path<(i64, String)>` keeps `(a, b): (i64, String)`). Identifier patterns are unwrapped only for `Path`, `Query`, `Json`, and `Form` (other identifier types pass through unchanged); any other non-identifier pattern is rejected with a compile error.
///    - Generate an Axum route handler named `__handler` inside an isolated `const` block: it binds the original extractor parameters explicitly, pulls the controller from `State<Arc<Controller>>`, calls the rewritten original method, and wraps the return value in `Json<T>` automatically.
/// 4. Leave methods not marked by a mapping macro untouched, without any modification.
///
/// ---
///
/// 实现 `#[rest_controller]` 宏的核心逻辑。
///
/// # 功能
/// 1. 解析基础路径参数（如 `#[rest_controller("/api")]`）。
/// 2. 扫描 impl 块中的所有方法，识别 `#[get_mapping]`、`#[post_mapping]` 等路由宏（只起标记作用，不移除）。
/// 3. 被 mapping 标记的方法：
///    - 原方法参数改为提取器的内部模式与内部类型（如 `Path(id): Path<i64>` → `id: i64`；嵌套元组解构 `Path((a, b)): Path<(i64, String)>` 保留 `(a, b): (i64, String)`）。普通标识符仅对 `Path`、`Query`、`Json`、`Form` 拆包（其他标识符类型原样透传），其他（非标识符）模式直接编译报错。
///    - 在独立 `const` 块中生成名为 `__handler` 的 Axum 路由 handler：显式绑定原始提取器参数，从 `State<Arc<Controller>>` 取控制器，调用改写后的原方法，并自动用 `Json<T>` 包裹返回值。
/// 4. 未被 mapping 标记的方法保持原样，不做任何修改。
pub(crate) fn rest_controller_macro(args: TokenStream, input: TokenStream) -> TokenStream {
    // 1. 解析基础路径
    let base_path = if args.is_empty() {
        "".to_string()
    } else {
        match syn::parse2::<LitStr>(args.clone().into()) {
            Ok(lit) => lit.value(),
            Err(_) => {
                return syn::Error::new(
                    Span::call_site(),
                    "#[rest_controller] expects a string literal path, e.g., #[rest_controller(\"/api\")]",
                )
                .to_compile_error()
                .into();
            }
        }
    };

    // 2. 解析 impl 块
    let mut item_impl = parse_macro_input!(input as ItemImpl);
    let controller_type = &item_impl.self_ty;

    // 3. 处理所有方法 + 收集路由信息
    let mut route_handlers = Vec::new();

    for item in &mut item_impl.items {
        if let ImplItem::Fn(method) = item {
            let method_name = method.sig.ident.clone();

            // 查找路由宏属性（只起标记作用，不移除）
            let mut route_info = None;
            for attr in &method.attrs {
                let http_method = if attr_path_ends_with(attr, "get_mapping") {
                    Some("get")
                } else if attr_path_ends_with(attr, "post_mapping") {
                    Some("post")
                } else if attr_path_ends_with(attr, "put_mapping") {
                    Some("put")
                } else if attr_path_ends_with(attr, "delete_mapping") {
                    Some("delete")
                } else {
                    None
                };

                if let Some(http_method) = http_method {
                    if route_info.is_some() {
                        return syn::Error::new_spanned(
                            attr,
                            "only one mapping attribute is allowed per controller method",
                        )
                        .to_compile_error()
                        .into();
                    }
                    let path = match parse_mapping_path(attr) {
                        Ok(path) => path,
                        Err(err) => return err.to_compile_error().into(),
                    };
                    route_info = Some((http_method, path));
                }
            }

            // 被 mapping 标记的方法：参数重写 + 生成 handler（返回值在 handler 中自动包裹为 Json）
            if let Some((http_method, method_path)) = route_info {
                let (axum_params, param_exprs) = match prepare_route_params(method) {
                    Ok(params) => params,
                    Err(err) => return err.to_compile_error().into(),
                };

                let full_path = combine_paths(&base_path, &method_path);

                // 获取原始返回类型，用于在 handler 中包裹为 Json
                let original_ret_ty = match &method.sig.output {
                    syn::ReturnType::Default => quote!(()),
                    syn::ReturnType::Type(_, ty) => quote!(#ty),
                };

                // 生成路由方法
                let router_method = match http_method {
                    "get" => quote! { ::simple_starter_web::axum::routing::get },
                    "post" => quote! { ::simple_starter_web::axum::routing::post },
                    "put" => quote! { ::simple_starter_web::axum::routing::put },
                    "delete" => quote! { ::simple_starter_web::axum::routing::delete },
                    _ => unreachable!(),
                };

                // 生成 handler 函数（固定名由每个 const 块隔离作用域）
                let handler_fn = if param_exprs.is_empty() {
                    quote! {
                        async fn __handler(
                            ::simple_starter_web::axum::extract::State(controller): ::simple_starter_web::axum::extract::State<std::sync::Arc<#controller_type>>
                        ) -> ::simple_starter_web::axum::Json<#original_ret_ty> {
                            ::simple_starter_web::axum::Json(controller.#method_name().await)
                        }
                    }
                } else {
                    quote! {
                        async fn __handler(
                            ::simple_starter_web::axum::extract::State(controller): ::simple_starter_web::axum::extract::State<std::sync::Arc<#controller_type>>,
                            #(#axum_params),*
                        ) -> ::simple_starter_web::axum::Json<#original_ret_ty> {
                            ::simple_starter_web::axum::Json(controller.#method_name(#(#param_exprs),*).await)
                        }
                    }
                };

                // 生成路由注册代码（用 const 块隔离生成的 handler 函数名，避免模块级命名冲突）
                let route_registration = quote! {
                    const _: () = {
                        #handler_fn

                        ::simple_starter_core::submit!(
                            ::simple_starter_web::__private::RouteFactory {
                                router: |container: &::simple_starter_core::ComponentContainer| {
                                    ::simple_starter_web::axum::Router::new()
                                        .route(#full_path, #router_method(__handler))
                                        .with_state(
                                            container.get_component::<#controller_type>()
                                                .expect(concat!("Failed to get ", stringify!(#controller_type), " component"))
                                        )
                                },
                            }
                        );
                    };
                };

                route_handlers.push(route_registration);
            }
        }
    }

    // 4. 生成最终代码
    let expanded = quote! {
        #item_impl

        #(#route_handlers)*
    };

    TokenStream::from(expanded)
}

/// Tries to recognize an Axum extractor type and returns its pattern path (generic arguments
/// stripped) plus its inner type.
/// Supported extractors: Path, Query, Json, Form
///
/// ---
///
/// 尝试识别 Axum 提取器类型，返回去掉泛型参数的 pattern 路径与内部类型。
/// 支持的提取器：Path、Query、Json、Form
fn try_extract_extractor(ty: &syn::Type) -> Option<(syn::Path, syn::Type)> {
    if let syn::Type::Path(type_path) = ty
        && type_path.qself.is_none()
        && let Some(segment) = type_path.path.segments.last()
    {
        let name = segment.ident.to_string();
        if matches!(name.as_str(), "Path" | "Query" | "Json" | "Form")
            && let syn::PathArguments::AngleBracketed(args) = &segment.arguments
            && let Some(syn::GenericArgument::Type(inner_ty)) = args.args.first()
        {
            let mut pattern_path = type_path.path.clone();
            if let Some(last) = pattern_path.segments.last_mut() {
                last.arguments = syn::PathArguments::None;
            }
            return Some((pattern_path, inner_ty.clone()));
        }
    }
    None
}

/// Tries to extract the inner type from any single-generic type, regardless of its name.
/// Used for tuple struct destructuring patterns (such as `Path(id): Path<i64>`): any type of the
/// form `Xxx<T>` is unwrapped.
///
/// ---
///
/// 尝试从任意单泛型类型中提取内部类型，不限名称。
/// 用于元组结构体解构模式（如 `Path(id): Path<i64>`），只要类型是 `Xxx<T>` 形式就解包。
fn try_extract_any_extractor(ty: &syn::Type) -> Option<syn::Type> {
    if let syn::Type::Path(type_path) = ty
        && type_path.qself.is_none()
        && let Some(segment) = type_path.path.segments.last()
        && let syn::PathArguments::AngleBracketed(args) = &segment.arguments
        && let Some(syn::GenericArgument::Type(inner_ty)) = args.args.first()
    {
        return Some(inner_ty.clone());
    }
    None
}

/// Rewrites controller method parameters into their inner patterns/types and produces the matching
/// handler parameter declarations and call arguments in the same pass.
///
/// # Rules
/// - A single-element tuple struct destructuring pattern (such as `Path(id): Path<i64>` or
///   `Path((a, b)): Path<(i64, String)>`) denotes an extractor. The method keeps the inner pattern
///   and inner type; the generated handler binds the extracted value with a generated identifier.
/// - An ordinary identifier pattern (such as `payload: Json<CreateUser>`) is rewritten only when
///   the type is a known extractor (`Path`, `Query`, `Json`, `Form`); otherwise it is passed
///   through unchanged.
/// - Other patterns are rejected with an explicit compile error instead of producing mismatched
///   call arguments.
///
/// ---
///
/// 将 controller 方法参数重写为内部模式与内部类型，并在同一轮处理中生成对应的 handler 参数声明与调用实参。
///
/// # 规则
/// - 单元素元组结构体解构模式（如 `Path(id): Path<i64>` 或 `Path((a, b)): Path<(i64, String)>`）
///   明确表示提取器：方法保留内部模式和内部类型，生成的 handler 用生成的标识符显式绑定提取值。
/// - 普通标识符模式（如 `payload: Json<CreateUser>`）仅在类型属于已知提取器
///   （`Path`、`Query`、`Json`、`Form`）时重写；其他类型原样透传。
/// - 其他模式直接返回明确的编译错误，避免生成不一致的调用实参。
fn prepare_route_params(
    method: &mut syn::ImplItemFn,
) -> syn::Result<(Vec<proc_macro2::TokenStream>, Vec<proc_macro2::TokenStream>)> {
    let mut axum_params = Vec::new();
    let mut param_exprs = Vec::new();

    for (idx, input) in method.sig.inputs.iter_mut().enumerate() {
        let syn::FnArg::Typed(pat_type) = input else {
            continue; // 跳过 self
        };
        let original_ty = pat_type.ty.clone();

        match pat_type.pat.as_ref() {
            syn::Pat::TupleStruct(tuple_struct) => {
                let inner_ty = try_extract_any_extractor(&original_ty).ok_or_else(|| {
                    syn::Error::new_spanned(
                        &pat_type.ty,
                        "#[rest_controller] expected a single-generic extractor type, e.g. `Path(id): Path<i64>`",
                    )
                })?;
                if tuple_struct.elems.len() != 1 {
                    return Err(syn::Error::new_spanned(
                        &tuple_struct.elems,
                        "#[rest_controller] extractor destructuring requires exactly one inner pattern",
                    ));
                }

                let extractor_path = tuple_struct.path.clone();
                let inner_pat = tuple_struct.elems.first().unwrap().clone();
                let binding = Ident::new(&format!("__arg{idx}"), Span::call_site());

                pat_type.pat = Box::new(inner_pat);
                pat_type.ty = Box::new(inner_ty);
                axum_params.push(quote!(#extractor_path(#binding): #original_ty));
                param_exprs.push(quote!(#binding));
            }
            syn::Pat::Ident(pat_ident) => {
                if let Some((extractor_path, inner_ty)) = try_extract_extractor(&original_ty) {
                    let binding = Ident::new(&format!("__arg{idx}"), Span::call_site());

                    pat_type.ty = Box::new(inner_ty);
                    axum_params.push(quote!(#extractor_path(#binding): #original_ty));
                    param_exprs.push(quote!(#binding));
                } else {
                    let pat = &pat_type.pat;
                    let ident = &pat_ident.ident;
                    axum_params.push(quote!(#pat: #original_ty));
                    param_exprs.push(quote!(#ident));
                }
            }
            _ => {
                return Err(syn::Error::new_spanned(
                    &pat_type.pat,
                    "#[rest_controller] does not support this parameter pattern; use an identifier or a single-element extractor tuple-struct pattern",
                ));
            }
        }
    }

    Ok((axum_params, param_exprs))
}
