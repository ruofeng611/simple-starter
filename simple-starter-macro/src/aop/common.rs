use crate::utils::macro_build_util::{
    collect_simple_arguments, get_type_last_ident, returns_result, turbofish_for_method,
};
use proc_macro::TokenStream;
use proc_macro2::{Span, TokenStream as TokenStream2};
use quote::{ToTokens, format_ident, quote};
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, Ident, ImplItemFn, LitStr, Signature, Token, Type, Visibility, bracketed};

/// Aspect protocol mode selected by `#[aspect(mode = "...")]`.
///
/// ---
///
/// 由 `#[aspect(mode = "...")]` 选择的切面协议模式。
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AspectMode {
    Typed,
    Simple,
}

pub(crate) struct AspectArgs {
    pub(crate) mode: AspectMode,
    pub(crate) advice: Vec<Type>,
}

/// Parses `#[aspect(mode = "typed"|"simple", advice = [Type, ...])]` arguments.
///
/// ---
///
/// 解析 `#[aspect(mode = "typed"|"simple", advice = [Type, ...])]` 参数。
pub(crate) fn parse_aspect_args(args: TokenStream) -> syn::Result<AspectArgs> {
    let mut mode = AspectMode::Typed;
    let mut advice = Vec::new();
    if args.is_empty() {
        return Ok(AspectArgs { mode, advice });
    }

    let parser = syn::meta::parser(|meta| {
        if meta.path.is_ident("mode") {
            let value: LitStr = meta.value()?.parse()?;
            mode = match value.value().as_str() {
                "typed" => AspectMode::Typed,
                "simple" => AspectMode::Simple,
                other => {
                    return Err(meta.error(format!(
                        "unsupported aspect mode '{other}'; supported: \"typed\", \"simple\""
                    )));
                }
            };
            Ok(())
        } else if meta.path.is_ident("advice") {
            let list: AdviceList = meta.value()?.parse()?;
            if list.0.is_empty() {
                return Err(meta.error("advice list must not be empty"));
            }
            advice.extend(list.0);
            Ok(())
        } else {
            Err(meta.error(
                "unsupported #[aspect] argument; supported: `mode = \"typed\"|\"simple\"`, `advice = [...]`",
            ))
        }
    });
    parser.parse(args)?;
    Ok(AspectArgs { mode, advice })
}

pub(crate) struct AdviceList(Vec<Type>);

impl Parse for AdviceList {
    fn parse(input: ParseStream) -> syn::Result<Self> {
        let content;
        bracketed!(content in input);
        let types = Punctuated::<Type, Token![,]>::parse_terminated(&content)?;
        Ok(Self(types.into_iter().collect()))
    }
}

/// Registers one unique advice type and its diagnostic label.
///
/// ---
///
/// 注册一个唯一的 advice 类型及其诊断标签。
pub(crate) fn register_advice_type(
    advice_ty: &Type,
    advice_types: &mut Vec<Type>,
    advice_names: &mut Vec<LitStr>,
) -> syn::Result<()> {
    let key = advice_ty.to_token_stream().to_string();
    if advice_types
        .iter()
        .any(|existing| existing.to_token_stream().to_string() == key)
    {
        return Ok(());
    }
    let name = get_type_last_ident(advice_ty)?;
    advice_types.push(advice_ty.clone());
    advice_names.push(LitStr::new(&name.to_string(), Span::call_site()));
    Ok(())
}

/// Removes and returns the advice types declared by `#[advise(...)]` attributes.
///
/// ---
///
/// 解析并移除 `#[advise(...)]` 属性，返回声明的 advice 类型。
pub(crate) fn take_advise_attributes(attrs: &mut Vec<Attribute>) -> syn::Result<Vec<Type>> {
    let mut advice_types = Vec::new();
    let mut remaining = Vec::with_capacity(attrs.len());

    for attr in std::mem::take(attrs) {
        if !attr.path().is_ident("advise") {
            remaining.push(attr);
            continue;
        }

        let parsed = match &attr.meta {
            syn::Meta::List(_) => {
                attr.parse_args_with(Punctuated::<Type, Token![,]>::parse_terminated)?
            }
            _ => {
                return Err(syn::Error::new(
                    attr.span(),
                    "#[advise] requires at least one advice type: #[advise(AdviceType)]",
                ));
            }
        };

        if parsed.is_empty() {
            return Err(syn::Error::new(
                attr.span(),
                "#[advise] requires at least one advice type: #[advise(AdviceType)]",
            ));
        }
        advice_types.extend(parsed);
    }

    *attrs = remaining;
    Ok(advice_types)
}

/// Parsed shape of one proxied method shared by the typed and simple aspect code generators.
///
/// ---
///
/// 强类型与轻量切面代码生成器共用的代理方法解析结果。
pub(crate) struct ProxyMethod<'a> {
    pub(crate) signature: &'a Signature,
    pub(crate) attrs: &'a [Attribute],
    pub(crate) vis: &'a Visibility,
    pub(crate) method_ident: &'a Ident,
    pub(crate) method_name: LitStr,
    pub(crate) is_async: bool,
    pub(crate) arguments: Vec<(Ident, Type)>,
}

impl<'a> ProxyMethod<'a> {
    /// Validates the receiver/arguments and captures the parts needed for code generation.
    ///
    /// ---
    ///
    /// 校验接收者与参数，并提取代码生成所需的方法组成部分。
    pub(crate) fn parse(method: &'a ImplItemFn) -> syn::Result<Self> {
        let signature = &method.sig;
        let method_ident = &signature.ident;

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
        Ok(Self {
            signature,
            attrs: &method.attrs,
            vis: &method.vis,
            method_ident,
            method_name: LitStr::new(&method_ident.to_string(), Span::call_site()),
            is_async: signature.asyncness.is_some(),
            arguments,
        })
    }

    /// Builds plain delegation for methods without advice.
    ///
    /// ---
    ///
    /// 为无 advice 的方法生成直接委托实现。
    pub(crate) fn build_delegation(&self) -> TokenStream2 {
        let method_ident = self.method_ident;
        let turbofish = turbofish_for_method(self.signature);
        let argument_idents = self.arguments.iter().map(|(ident, _)| ident);
        let call = quote! { self.inner.#method_ident #turbofish (#(#argument_idents),*) };
        let body = if self.is_async {
            quote! { #call.await }
        } else {
            call
        };
        let attrs = self.attrs;
        let vis = self.vis;
        let signature = self.signature;
        quote! {
            #(#attrs)*
            #vis #signature { #body }
        }
    }

    /// Validates the extra requirements imposed on advised methods.
    ///
    /// ---
    ///
    /// 校验被通知方法需要满足的额外约束。
    pub(crate) fn validate_advised(&self) -> syn::Result<()> {
        if !self.is_async {
            return Err(syn::Error::new(
                self.signature.span(),
                format!(
                    "#[advise] method '{}' must be async and return anyhow::Result<T>",
                    self.method_ident
                ),
            ));
        }
        if !self.signature.generics.params.is_empty()
            || self.signature.generics.where_clause.is_some()
        {
            return Err(syn::Error::new(
                self.signature.generics.span(),
                format!(
                    "#[advise] method '{}' must not be generic",
                    self.method_ident
                ),
            ));
        }
        if !returns_result(&self.signature.output) {
            return Err(syn::Error::new(
                self.signature.output.span(),
                format!(
                    "#[advise] method '{}' must return anyhow::Result<T>",
                    self.method_ident
                ),
            ));
        }
        Ok(())
    }
}

/// Resolved advice / aspect field identifiers for one advice type.
///
/// ---
///
/// 单个 advice 类型对应的局部变量与切面字段标识符。
pub(crate) struct AdviceBinding {
    pub(crate) local: Ident,
    pub(crate) field: Ident,
}

/// Resolves the advice local/field identifiers for the advice types applied to a method.
///
/// ---
///
/// 解析方法上生效的 advice 类型对应的局部变量与字段标识符。
pub(crate) fn resolve_advice_bindings(
    advice_types: &[Type],
    all_advice_types: &[Type],
) -> syn::Result<Vec<AdviceBinding>> {
    advice_types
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
            Ok(AdviceBinding {
                local: format_ident!("__advice_{}", index),
                field: format_ident!("__aspect_{}", index),
            })
        })
        .collect()
}

/// Generates `Arc::clone` local bindings for the resolved advice components.
///
/// ---
///
/// 为解析出的 advice 组件生成 `Arc::clone` 局部绑定语句。
pub(crate) fn advice_clone_statements(bindings: &[AdviceBinding]) -> Vec<TokenStream2> {
    bindings
        .iter()
        .map(|binding| {
            let local = &binding.local;
            let field = &binding.field;
            quote! {
                let #local = ::std::sync::Arc::clone(&self.#field);
            }
        })
        .collect()
}
