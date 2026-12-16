use crate::aop::common::{ProxyMethod, advice_clone_statements, resolve_advice_bindings};
use proc_macro2::TokenStream as TokenStream2;
use quote::quote;
use syn::{ImplItemFn, Type};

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
    let shape = ProxyMethod::parse(method)?;
    if advice_types.is_empty() {
        return Ok(shape.build_delegation());
    }
    shape.validate_advised()?;

    let argument_idents: Vec<_> = shape.arguments.iter().map(|(ident, _)| ident).collect();
    let argument_types: Vec<_> = shape.arguments.iter().map(|(_, ty)| ty).collect();
    let bindings = resolve_advice_bindings(advice_types, all_advice_types)?;
    let advice_locals: Vec<_> = bindings
        .iter()
        .map(|binding| binding.local.clone())
        .collect();
    let advice_clones = advice_clone_statements(&bindings);

    let tuple_indexes: Vec<_> = (0..argument_idents.len()).map(syn::Index::from).collect();
    let args_empty = argument_idents.is_empty();
    let method_ident = shape.method_ident;
    let method_name = &shape.method_name;
    let attrs = shape.attrs;
    let vis = shape.vis;
    let inputs = &shape.signature.inputs;
    let output = &shape.signature.output;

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
