use crate::aop::common::{ProxyMethod, advice_clone_statements, resolve_advice_bindings};
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::quote;
use syn::{ImplItemFn, LitInt, Type};

/// Builds one simple-aspect proxy method (before/after chain or plain delegation).
///
/// ---
///
/// 生成单个轻量切面代理方法（before/after 链或直接委托）。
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
    let bindings = resolve_advice_bindings(advice_types, all_advice_types)?;
    let advice_locals: Vec<_> = bindings
        .iter()
        .map(|binding| binding.local.clone())
        .collect();
    let advice_clones = advice_clone_statements(&bindings);
    let aspect_refs = advice_locals.iter().map(|local| {
        quote! {
            &*#local as &dyn ::simple_starter_aop::simple::SimpleAspect
        }
    });
    let count = LitInt::new(&advice_locals.len().to_string(), Span::call_site());

    let method_ident = shape.method_ident;
    let method_name = &shape.method_name;
    let attrs = shape.attrs;
    let vis = shape.vis;
    let inputs = &shape.signature.inputs;
    let output = &shape.signature.output;

    Ok(quote! {
        #(#attrs)*
        #vis async fn #method_ident(#inputs) #output {
            let __ctx = ::simple_starter_aop::MethodContext::new(&self.component, #method_name);
            let __inner = ::std::sync::Arc::clone(&self.inner);
            #(#advice_clones)*
            let __aspects: [&dyn ::simple_starter_aop::simple::SimpleAspect; #count] = [#(#aspect_refs),*];
            ::simple_starter_aop::simple::run_simple(
                &__aspects,
                &__ctx,
                move || async move { __inner.#method_ident(#(#argument_idents),*).await },
            )
            .await
        }
    })
}
