use crate::utils::macro_build_util::{
    ImplicitBinding, get_result_inner_type, get_short_type_name_from_type,
    parse_and_strip_binding_attrs, resolve_binding,
};
use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::quote;
use syn::parse::Parser;
use syn::{FnArg, Ident, ItemFn, LitStr, ReturnType, parse_macro_input, spanned::Spanned};

/// Implements the core logic of the `#[provider]` macro.
///
/// # Behavior
/// Turns a function into a component factory. It suits scenarios where `#[component]` cannot be
/// added to a struct (such as third-party library types).
/// Function parameters are injected from the container automatically unless marked with
/// `#[value("config.path")]`, which binds the parameter directly from the merged configuration.
/// Both synchronous and asynchronous functions are supported. The return type may be
/// `Result<T, E>` / `anyhow::Result<T>` (the inner `T` is extracted as the component type and the
/// error is propagated with `?`), or the component type `T` directly.
///
/// # Arguments
/// - `name`: the component name (optional).
/// - `destroy_method`: destruction logic; accepts a function path or a closure expression.
/// - `condition`: registration condition (optional; evaluated once at registration time).
/// - `primary`: a value-less flag declaring this instance as the primary instance of the return
///   type, which is returned with priority when injecting by type; a type has at most one
///   primary.
///
/// ---
///
/// 实现 `#[provider]` 宏的核心逻辑。
///
/// # 功能
/// 将一个函数转换为组件工厂。适用于无法给结构体添加 `#[component]` 的场景（如第三方库类型）。
/// 函数参数默认自动从容器注入；标记 `#[value("config.path")]` 时改为直接从合并后的配置
/// 绑定具体值。
/// 支持同步与异步函数；返回值可以是 `Result<T, E>` / `anyhow::Result<T>`
/// （自动提取内部类型 `T` 作为组件类型，错误经 `?` 向上传播），也可以直接返回组件类型 `T`。
///
/// # 参数
/// - `name`: 组件名称（可选）。
/// - `destroy_method`: 销毁逻辑，支持函数路径或闭包表达式。
/// - `condition`: 注册条件（可选，注册期求值一次）。
/// - `primary`: 无值标记，声明该实例为返回类型的首要（primary）实例，
///   按类型注入时优先返回；同一类型至多一个 primary。
pub(crate) fn provider_macro(args: TokenStream, input: TokenStream) -> TokenStream {
    let mut func = parse_macro_input!(input as ItemFn);

    // 1. 解析宏参数
    let (component_name, destroy_method, condition, primary) = match parse_provider_args(args) {
        Ok(val) => val,
        Err(err) => return err.to_compile_error().into(),
    };

    // 2. 解析返回值类型 T
    // Provider 函数声明的完整返回类型 (例如: anyhow::Result<MyComponent>)
    let fn_return_type = match &func.sig.output {
        ReturnType::Type(_, ty) => ty.as_ref().clone(),
        ReturnType::Default => {
            return syn::Error::new(
                func.sig.span(),
                "Component provider function must return a type (e.g., anyhow::Result<T>)",
            )
            .to_compile_error()
            .into();
        }
    };

    // 尝试剥离 Result<T> 获取内部组件类型 T；未包裹 Result 时直接使用返回类型 T。
    let result_inner_type = get_result_inner_type(&fn_return_type).cloned();
    let returns_result = result_inner_type.is_some();
    let component_type = result_inner_type.unwrap_or_else(|| fn_return_type.clone());
    let is_async = func.sig.asyncness.is_some();

    // 确定组件名称 (使用剥离后的类型 T)
    let final_component_name = match component_name {
        Some(n) => n,
        None => get_short_type_name_from_type(&component_type),
    };

    // 3. 解析函数参数（处理依赖注入）
    let mut dependencies_names = Vec::new();
    let mut trait_dependency_type_ids: Vec<proc_macro2::TokenStream> = Vec::new();
    let mut type_dependency_type_ids: Vec<proc_macro2::TokenStream> = Vec::new();
    let mut arg_preparations = Vec::new(); // 生成从容器获取参数的代码
    let mut call_args = Vec::new(); // 生成函数调用时的参数列表

    for (i, arg) in func.sig.inputs.iter_mut().enumerate() {
        match arg {
            FnArg::Receiver(_) => {
                return syn::Error::new(
                    arg.span(),
                    "Component provider function cannot have 'self' argument",
                )
                .to_compile_error()
                .into();
            }
            FnArg::Typed(pat_type) => {
                let explicit =
                    match parse_and_strip_binding_attrs(&mut pat_type.attrs, "provider argument") {
                        Ok(parsed) => parsed,
                        Err(err) => return err.to_compile_error().into(),
                    };

                let arg_var_name = Ident::new(&format!("arg_{}", i), Span::call_site());

                let resolved = match resolve_binding(
                    explicit,
                    ImplicitBinding::Container,
                    &pat_type.ty,
                    "provider argument",
                ) {
                    Ok(resolved) => resolved,
                    Err(err) => return err.to_compile_error().into(),
                };
                if let Some(name) = resolved.dependency_name {
                    dependencies_names.push(name);
                }
                if let Some(dependency) = resolved.trait_dependency {
                    trait_dependency_type_ids.push(dependency);
                }
                if let Some(dependency) = resolved.type_dependency {
                    type_dependency_type_ids.push(dependency);
                }
                let retrieval = resolved.retrieval;
                arg_preparations.push(quote! {
                    let #arg_var_name = #retrieval;
                });

                call_args.push(arg_var_name);
            }
        }
    }

    // 4. 生成 Wrapper 构造逻辑
    let func_name = &func.sig.ident;

    // 按函数同步/异步与返回类型是否包裹 Result 生成对应调用表达式：
    // - async fn: 先 `.await`；同步 fn: 直接调用
    // - Result<T, E>: 再 `?` 传播错误；直接返回 T: 不再 `?`
    let provider_call = quote! { #func_name(#(#call_args),*) };
    let provider_call = if is_async {
        quote! { #provider_call.await }
    } else {
        provider_call
    };
    let provider_call = if returns_result {
        quote! { #provider_call? }
    } else {
        provider_call
    };

    // Create Fn: 包装原函数调用（借用容器与全局配置，注入参数经容器解析）
    let create_fn_impl = quote! {
        Box::new(move |container: &std::sync::Arc<::simple_starter_core::ComponentContainer>, _config: &std::sync::Arc<::simple_starter_core::toml::Value>| {
            Box::pin(async move {
                // 先准备所有参数
                #(#arg_preparations)*
                // 调用原 Provider 函数
                let instance = #provider_call;
                Ok(instance)
            })
        })
    };

    // Destroy Fn: 处理销毁逻辑
    let destroy_fn_impl = if let Some(expr) = destroy_method {
        quote! {
            Some(Box::new(|c: #component_type| -> ::simple_starter_core::BoxFuture<'static, ::simple_starter_core::anyhow::Result<()>> {
                Box::pin(async move {
                    // 调用用户提供的销毁表达式 (可以是函数名或闭包)
                    let _ = (#expr)(c).await?;
                    Ok(())
                })
            }))
        }
    } else {
        quote! { None }
    };

    // 5. 生成条件声明（条件表达式包进惰性闭包，注册期求值一次）
    let condition_impl = match condition {
        Some(expr) => quote! { Some(|| #expr) },
        None => quote! { None },
    };

    // 6. 生成 Inventory 注册代码
    let inventory_impl = quote! {
        ::simple_starter_core::submit! {
            ::simple_starter_core::__private::ComponentProcessorFactory {
                type_id: ::std::any::TypeId::of::<#component_type>(),
                dependencies: &[#(#dependencies_names),*],
                trait_dependencies: &[#(#trait_dependency_type_ids),*],
                type_dependencies: &[#(#type_dependency_type_ids),*],
                name: #final_component_name,
                condition: #condition_impl,
                constructor: || {
                    let wrapper = ::simple_starter_core::ComponentWrapper::<#component_type>::new(
                        #create_fn_impl,
                        None, // Provider 模式下 Init 逻辑通常包含在 create 中
                        #destroy_fn_impl
                    );
                    Box::new(wrapper)
                }
            }
        }
    };

    // 7. primary 标记：按返回类型登记首要实例（与组件注册共用同一实例名）
    let primary_registration = if primary {
        quote! {
            ::simple_starter_core::submit! {
                ::simple_starter_core::__private::PrimaryRegistration {
                    type_id: ::std::any::TypeId::of::<#component_type>(),
                    name: #final_component_name,
                }
            }
        }
    } else {
        quote! {}
    };

    // 8. 输出结果
    let output = quote! {
        #func
        #inventory_impl
        #primary_registration
    };

    output.into()
}

/// Parsed result of the provider macro arguments: (name, destroy_method, condition, primary)
///
/// ---
///
/// provider 宏参数解析结果：(name, destroy_method, condition, primary)
type ProviderArgs = (Option<String>, Option<syn::Expr>, Option<syn::Expr>, bool);

/// Parses the provider macro arguments.
///
/// ---
///
/// 解析 provider 宏参数
fn parse_provider_args(args: TokenStream) -> syn::Result<ProviderArgs> {
    let mut name = None;
    let mut destroy_method: Option<syn::Expr> = None;
    let mut condition: Option<syn::Expr> = None;
    let mut primary = false;

    if args.is_empty() {
        return Ok((None, None, None, false));
    }

    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("name") {
            let value: LitStr = meta.value()?.parse()?;
            name = Some(value.value());
            Ok(())
        } else if meta.path.is_ident("destroy_method") {
            // 直接解析为表达式，支持路径或闭包
            let expr: syn::Expr = meta.value()?.parse()?;
            destroy_method = Some(expr);
            Ok(())
        } else if meta.path.is_ident("condition") {
            // 直接解析为表达式（如 ComponentCondition::on_missing_trait::<dyn X>()），嵌入惰性闭包
            let expr: syn::Expr = meta.value()?.parse()?;
            condition = Some(expr);
            Ok(())
        } else if meta.path.is_ident("primary") {
            // 无值标记：声明本实例为返回类型的首要实例
            primary = true;
            Ok(())
        } else {
            Err(meta.error("unsupported property"))
        }
    });

    // 支持位置参数简写: #[provider("name")]
    if let Ok(lit) = syn::parse2::<LitStr>(args.clone().into()) {
        return Ok((Some(lit.value()), None, None, false));
    }

    // Key-Value 解析
    Parser::parse2(parser, args.clone().into())?;

    Ok((name, destroy_method, condition, primary))
}
