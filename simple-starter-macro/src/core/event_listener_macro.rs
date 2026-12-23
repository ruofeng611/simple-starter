use proc_macro::TokenStream;
use quote::quote;
use syn::spanned::Spanned;
use syn::{GenericArgument, ItemImpl, PathArguments};

/// Handles `#[event_listener]` applied to an `impl EventListener<E> for Type` block.
///
/// Generates an `EventListenerRegistration`: a listener mapping from the event type to the
/// implementing component, which the publisher walks through during the container readiness
/// batch (`after_all_ready`) to build the event type index.
///
/// The adapter restores a `Box<dyn AnyEventListener>` from the type-erased component instance
/// (`Arc<dyn Any + Send + Sync>`) through a safe downcast plus a forward coercion, without
/// relying on any assumption about the vtable layout.
///
/// ---
///
/// 处理 `#[event_listener]` 作用于 `impl EventListener<E> for Type` 块。
///
/// 生成 `EventListenerRegistration` 注册：事件类型 ↔ 实现组件的监听器映射，
/// 发布器在容器就绪批次（`after_all_ready`）遍历收集构建事件类型索引。
///
/// adapter 从组件的类型擦除实例（`Arc<dyn Any + Send + Sync>`）经
/// safe downcast + 正向 coercion 还原为 `Box<dyn AnyEventListener>`，
/// 不依赖 vtable 布局假设。
pub(crate) fn event_listener_on_impl(
    _args: TokenStream,
    item_impl: ItemImpl,
) -> syn::Result<TokenStream> {
    // 提取 trait 路径和实现类型，验证必须有 trait
    let impl_type = &item_impl.self_ty;
    let (_, trait_path, _) = item_impl.trait_.as_ref().ok_or_else(|| {
        syn::Error::new(
            item_impl.span(),
            "#[event_listener] requires an impl block with a trait: 'impl EventListener<E> for Type'",
        )
    })?;

    // 验证 trait 名并提取事件类型 E
    let event_type = extract_event_type(trait_path)?;

    // trait_path 转为 Type 才能用于 TypeId::of::<dyn Trait>()
    let trait_type: syn::Type = syn::Type::Path(syn::TypePath {
        qself: None,
        path: trait_path.clone(),
    });

    // 事件监听器注册（发布器 init 收集用）
    let listener_registration = quote! {
        ::simple_starter_core::submit! {
            ::simple_starter_core::__private::EventListenerRegistration {
                event_type_id: ::std::any::TypeId::of::<#event_type>(),
                impl_type_id: ::std::any::TypeId::of::<#impl_type>(),
                adapter: |arc_any: ::std::sync::Arc<dyn ::std::any::Any + Send + Sync>|
                    -> ::std::boxed::Box<dyn ::simple_starter_core::__private::AnyEventListener>
                {
                    // 还原链路全程 safe，不依赖 vtable 布局假设：
                    // safe downcast Any → 具体实现类型（按 Any vtable 的 type_id 槽比对）
                    let arc_impl: ::std::sync::Arc<#impl_type> = arc_any
                        .downcast::<#impl_type>()
                        .unwrap_or_else(|_| {
                            ::std::panic!(
                                "Component instance type mismatch while resolving event listener for '{}'",
                                ::std::any::type_name::<#impl_type>()
                            )
                        });
                    // 正向 coercion 具体类型 → dyn EventListener<E>（完整 vtable）
                    let listener: ::std::sync::Arc<dyn #trait_type> = arc_impl;
                    ::std::boxed::Box::new(
                        ::simple_starter_core::__private::TypedListenerAdapter { inner: listener },
                    )
                },
            }
        }
    };

    let output = quote! {
        #item_impl
        #listener_registration
    };

    Ok(output.into())
}

/// Extracts the event type E from the trait path:
/// `impl EventListener<UserLoginEvent> for UserService` → `UserLoginEvent`
///
/// ---
///
/// 从 trait 路径提取事件类型 E：
/// `impl EventListener<UserLoginEvent> for UserService` → `UserLoginEvent`
fn extract_event_type(trait_path: &syn::Path) -> syn::Result<syn::Type> {
    let segment = trait_path.segments.last().ok_or_else(|| {
        syn::Error::new(trait_path.span(), "#[event_listener] requires a trait path")
    })?;

    if segment.ident != "EventListener" {
        return Err(syn::Error::new(
            segment.ident.span(),
            "#[event_listener] only supports 'impl EventListener<E> for Type'",
        ));
    }

    match &segment.arguments {
        PathArguments::AngleBracketed(args) => {
            let event_arg = args.args.first().ok_or_else(|| {
                syn::Error::new(
                    args.span(),
                    "EventListener requires a type argument: 'impl EventListener<E> for Type'",
                )
            })?;
            match event_arg {
                GenericArgument::Type(ty) => Ok(ty.clone()),
                _ => Err(syn::Error::new(
                    event_arg.span(),
                    "EventListener type argument must be a concrete event type",
                )),
            }
        }
        _ => Err(syn::Error::new(
            segment.arguments.span(),
            "EventListener requires a type argument: 'impl EventListener<E> for Type'",
        )),
    }
}
