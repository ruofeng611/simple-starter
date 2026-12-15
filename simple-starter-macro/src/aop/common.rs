use crate::utils::macro_build_util::get_type_last_ident;
use proc_macro::TokenStream;
use proc_macro2::Span;
use quote::ToTokens;
use syn::parse::{Parse, ParseStream, Parser};
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{Attribute, LitStr, Token, Type, bracketed};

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
