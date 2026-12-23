use crate::aop::common::{
    AspectMode, parse_aspect_args, register_advice_type, take_advise_attributes,
};
use crate::aop::simple_codegen::build_proxy_method as build_simple_method;
use crate::aop::typed_codegen::build_proxy_method as build_typed_method;
use crate::utils::macro_build_util::{
    attr_path_ends_with, get_last_path_ident, get_type_last_ident,
};
use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{ToTokens, format_ident, quote};
use syn::spanned::Spanned;
use syn::{ImplItem, ItemImpl, LitStr, Type};

/// Handles `#[aspect]` applied to an `impl Trait for Type` block.
///
/// ---
///
/// 处理 `#[aspect]` 作用于 `impl Trait for Type` 块。
pub(crate) fn aspect_on_impl(args: TokenStream, mut item: ItemImpl) -> syn::Result<TokenStream> {
    let aspect_args = parse_aspect_args(args)?;
    let mode = aspect_args.mode;
    let global_advice_types = aspect_args.advice;

    let (trait_path, self_ty) = match item.trait_.as_ref() {
        Some((_, path, _)) => (path.clone(), (*item.self_ty).clone()),
        None => {
            return Err(syn::Error::new(
                item.span(),
                "#[aspect] requires a trait impl block: impl Trait for Type",
            ));
        }
    };

    if !item.generics.params.is_empty() || item.generics.where_clause.is_some() {
        return Err(syn::Error::new(
            item.generics.span(),
            "#[aspect] does not support generic impl blocks",
        ));
    }

    let concrete_ident = get_type_last_ident(&self_ty)?;
    let trait_ident = get_last_path_ident(&trait_path)?;

    if item
        .attrs
        .iter()
        .any(|attr| attr_path_ends_with(attr, "injectable"))
    {
        return Err(syn::Error::new(
            Span::call_site(),
            "#[aspect] already registers the generated proxy for trait injection; remove #[injectable] from the original impl",
        ));
    }
    item.attrs
        .retain(|attr| !attr_path_ends_with(attr, "async_trait"));

    let proxy_ident = format_ident!(
        "__SimpleStarterAspectProxy_{}_{}",
        concrete_ident,
        trait_ident
    );

    let mut original_methods: Vec<ImplItem> = Vec::new();
    let mut proxy_methods: Vec<TokenStream2> = Vec::new();
    let mut advice_types: Vec<Type> = Vec::new();
    let mut advice_names: Vec<LitStr> = Vec::new();

    for advice_ty in &global_advice_types {
        register_advice_type(advice_ty, &mut advice_types, &mut advice_names)?;
    }

    for impl_item in std::mem::take(&mut item.items) {
        match impl_item {
            ImplItem::Fn(mut method) => {
                let method_advice = take_advise_attributes(&mut method.attrs)?;
                for advice_ty in &method_advice {
                    register_advice_type(advice_ty, &mut advice_types, &mut advice_names)?;
                }

                let mut effective_advice = global_advice_types.clone();
                for advice_ty in method_advice {
                    if !effective_advice.iter().any(|existing| {
                        existing.to_token_stream().to_string()
                            == advice_ty.to_token_stream().to_string()
                    }) {
                        effective_advice.push(advice_ty);
                    }
                }

                let proxy_method = match mode {
                    AspectMode::Typed => {
                        build_typed_method(&method, &effective_advice, &advice_types)?
                    }
                    AspectMode::Simple => {
                        build_simple_method(&method, &effective_advice, &advice_types)?
                    }
                };
                proxy_methods.push(proxy_method);
                original_methods.push(ImplItem::Fn(method));
            }
            other => {
                return Err(syn::Error::new(
                    other.span(),
                    "#[aspect] impl blocks may only contain methods",
                ));
            }
        }
    }

    if advice_types.is_empty() {
        return Err(syn::Error::new(
            item.span(),
            "#[aspect] requires at least one advice: #[aspect(advice = [AdviceType])] or #[advise(AdviceType)]",
        ));
    }

    let advice_fields: Vec<_> = advice_types
        .iter()
        .enumerate()
        .map(|(index, _)| format_ident!("__aspect_{}", index))
        .collect();

    let advice_anchors = advice_types.iter().map(|advice_ty| {
        quote! {
            const _: ::std::any::TypeId = ::std::any::TypeId::of::<#advice_ty>();
        }
    });
    let advice_names_lits = advice_names.iter();
    let advice_resolve = advice_types
        .iter()
        .zip(advice_fields.iter())
        .map(|(advice_ty, field)| {
            quote! {
                let #field = ::simple_starter_aop::__private::resolve_advice::<#advice_ty>(container)?;
            }
        });
    let advice_type_ids = advice_types
        .iter()
        .map(|advice_ty| quote! { ::std::any::TypeId::of::<#advice_ty>() });
    let advice_struct_fields = advice_types
        .iter()
        .zip(advice_fields.iter())
        .map(|(advice_ty, field)| quote! { #field: ::std::sync::Arc<#advice_ty> });
    let advice_field_inits = advice_fields.iter().map(|field| quote! { #field });

    item.items = original_methods;
    let original_impl = quote! {
        #[::simple_starter_core::async_trait]
        #item
    };

    let output = quote! {
        #original_impl

        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        struct #proxy_ident {
            inner: ::std::sync::Arc<#self_ty>,
            component: ::std::string::String,
            #(#advice_struct_fields,)*
        }

        #[::simple_starter_core::injectable]
        #[::simple_starter_core::async_trait]
        impl #trait_path for #proxy_ident {
            #(#proxy_methods)*
        }

        #(#advice_anchors)*

        ::simple_starter_core::submit! {
            ::simple_starter_aop::__private::AspectRegistration {
                target_type: ::std::any::TypeId::of::<#self_ty>(),
                advice_types: &[#(#advice_type_ids),*],
                advice_names: &[#(#advice_names_lits),*],
                wrap: |inner, component_name| {
                    ::std::boxed::Box::new(
                        ::simple_starter_aop::__private::ProxyProcessor::<#self_ty, #proxy_ident>::new(
                            inner,
                            |inner: ::std::sync::Arc<#self_ty>,
                             container: &::simple_starter_core::ComponentContainer,
                             component: ::std::string::String|
                             -> ::simple_starter_core::anyhow::Result<#proxy_ident> {
                                #(#advice_resolve)*
                                Ok(#proxy_ident {
                                    inner,
                                    component,
                                    #(#advice_field_inits,)*
                                })
                            },
                            component_name,
                        ),
                    )
                },
            }
        }
    };

    Ok(output.into())
}
