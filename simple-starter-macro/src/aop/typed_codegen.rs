use crate::utils::macro_build_util::{
    collect_simple_arguments, returns_result, turbofish_for_method,
};
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{ToTokens, format_ident, quote};
use syn::spanned::Spanned;
use syn::{ImplItemFn, LitStr, Type};

/// Builds one proxy method (typed around or plain delegation).
///
/// ---
///
/// 生成单个代理方法（强类型环绕或直接委托）。
pub(crate) fn build_proxy_method(
    method: &ImplItemFn,
    advice_types: &[Type],
    all_advice_types: &[Type],
) -> syn::Result<TokenStream2> {
    let signature = &method.sig;
    let method_ident = &signature.ident;
    let attrs = &method.attrs;
    let vis = &method.vis;
    let inputs = &signature.inputs;
    let output = &signature.output;
    let is_async = signature.asyncness.is_some();

    let receiver = signature.receiver().ok_or_else(|| {
        syn::Error::new(
            signature.span(),
            format!("#[aspect] method '{}' must take &self", method_ident),
        )
    })?;
    if receiver.reference.is_none() || receiver.mutability.is_some() {
        return Err(syn::Error::new(
            receiver.span(),
            format!(
                "#[aspect] method '{}' must take &self (shared receiver)",
                method_ident
            ),
        ));
    }

    let arguments = collect_simple_arguments(signature)?;

    if advice_types.is_empty() {
        let turbofish = turbofish_for_method(signature);
        let argument_idents = arguments.iter().map(|(ident, _)| ident);
        let call = quote! { self.inner.#method_ident #turbofish (#(#argument_idents),*) };
        let body = if is_async {
            quote! { #call.await }
        } else {
            call
        };
        return Ok(quote! {
            #(#attrs)*
            #vis #signature { #body }
        });
    }

    if !is_async {
        return Err(syn::Error::new(
            signature.span(),
            format!(
                "#[advise] method '{}' must be async and return anyhow::Result<T>",
                method_ident
            ),
        ));
    }
    if !signature.generics.params.is_empty() || signature.generics.where_clause.is_some() {
        return Err(syn::Error::new(
            signature.generics.span(),
            format!("#[advise] method '{}' must not be generic", method_ident),
        ));
    }
    if !returns_result(output) {
        return Err(syn::Error::new(
            output.span(),
            format!(
                "#[advise] method '{}' must return anyhow::Result<T>",
                method_ident
            ),
        ));
    }

    let argument_idents: Vec<_> = arguments.iter().map(|(ident, _)| ident).collect();
    let argument_types: Vec<_> = arguments.iter().map(|(_, ty)| ty).collect();
    let method_name = LitStr::new(&method_ident.to_string(), Span::call_site());

    let advice_locals: Vec<_> = advice_types
        .iter()
        .map(|advice_ty| {
            let index = all_advice_types
                .iter()
                .position(|existing| {
                    existing.to_token_stream().to_string()
                        == advice_ty.to_token_stream().to_string()
                })
                .ok_or_else(|| {
                    syn::Error::new(advice_ty.span(), "advice type was not registered")
                })?;
            Ok(format_ident!("__advice_{}", index))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let advice_fields: Vec<_> = advice_types
        .iter()
        .map(|advice_ty| {
            let index = all_advice_types
                .iter()
                .position(|existing| {
                    existing.to_token_stream().to_string()
                        == advice_ty.to_token_stream().to_string()
                })
                .ok_or_else(|| {
                    syn::Error::new(advice_ty.span(), "advice type was not registered")
                })?;
            Ok(format_ident!("__aspect_{}", index))
        })
        .collect::<syn::Result<Vec<_>>>()?;

    let tuple_indexes: Vec<_> = (0..argument_idents.len()).map(syn::Index::from).collect();
    let args_empty = argument_idents.is_empty();

    fn build_layers(
        depth: usize,
        arg_var: &TokenStream2,
        advice_locals: &[proc_macro2::Ident],
        method_ident: &proc_macro2::Ident,
        tuple_indexes: &[syn::Index],
        args_empty: bool,
    ) -> TokenStream2 {
        if depth == advice_locals.len() {
            return quote! {
                __inner.#method_ident(#(#arg_var.#tuple_indexes),*).await
            };
        }

        let next_var: TokenStream2 = if args_empty {
            quote! { _args }
        } else {
            quote! { __args }
        };
        let inner = build_layers(
            depth + 1,
            &next_var,
            advice_locals,
            method_ident,
            tuple_indexes,
            args_empty,
        );
        let advice_local = &advice_locals[depth];

        quote! {
            ::simple_starter_aop::Around::around(
                &*#advice_local,
                &__ctx,
                #arg_var,
                move |#next_var| async move { #inner },
            )
            .await
        }
    }

    let expression = build_layers(
        0,
        &quote! { __args },
        &advice_locals,
        method_ident,
        &tuple_indexes,
        args_empty,
    );

    let advice_clones = advice_locals
        .iter()
        .zip(advice_fields.iter())
        .map(|(local, field)| {
            quote! {
                let #local = ::std::sync::Arc::clone(&self.#field);
            }
        });
    let tuple_type = quote! { (#(#argument_types,)*) };

    Ok(quote! {
        #(#attrs)*
        #vis async fn #method_ident(#inputs) #output {
            let __ctx = ::simple_starter_aop::MethodContext::new(&self.component, #method_name);
            let __args: #tuple_type = (#(#argument_idents,)*);
            let __inner = ::std::sync::Arc::clone(&self.inner);
            #(#advice_clones)*
            #expression
        }
    })
}
