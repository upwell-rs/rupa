//! Which bit `enumset` gives each variant in a set: its discriminant, unless
//! `#[enumset(map = "..")]` says otherwise.

use proc_macro2::TokenStream;
use quote::quote;
use syn::meta::ParseNestedMeta;
use syn::{Attribute, Expr, ExprLit, Ident, Lit};

/// How `enumset` turns a discriminant into a bit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BitMap {
    /// The discriminant is the bit.
    Lsb,
    /// The bits count down from the highest of this many.
    Msb(u32),
    /// The discriminant is the bit's mask.
    Mask,
    /// Discriminants past the number of variants take the bits left.
    Compact,
}

impl BitMap {
    /// The map the `#[enumset(..)]` of `attrs` asks for. What `enumset`
    /// itself refuses is left to it.
    pub(super) fn parse(attrs: &[Attribute]) -> Self {
        let mut map = None;
        let mut repr = None;

        for attr in attrs.iter().filter(|attr| attr.path().is_ident("enumset")) {
            let _refused_by_enumset = attr.parse_nested_meta(|meta| {
                let text = text(&meta)?;

                if meta.path.is_ident("map") {
                    map = text;
                } else if meta.path.is_ident("repr") {
                    repr = text;
                }

                Ok(())
            });
        }

        match map.as_deref() {
            Some("mask") => Self::Mask,
            Some("compact") => Self::Compact,
            Some("msb") => repr
                .and_then(|repr| repr.strip_prefix('u')?.parse().ok())
                .map_or(Self::Lsb, Self::Msb),
            _ => Self::Lsb,
        }
    }

    /// The bits of `variants` of `Self`, as a `&'static [i64]`.
    pub(super) fn bits<'v>(
        self,
        ms: &TokenStream,
        variants: impl Iterator<Item = &'v Ident>,
    ) -> TokenStream {
        let discriminants =
            variants.map(|variant| quote!(Self::#variant as ::core::primitive::i64));

        match self {
            Self::Lsb => quote!(&[#(#discriminants),*]),
            Self::Msb(width) => {
                let highest = i64::from(width) - 1;

                quote!(&[#(#highest - (#discriminants)),*])
            }
            Self::Mask => quote! {
                &[#((#discriminants).trailing_zeros() as ::core::primitive::i64),*]
            },
            Self::Compact => quote!(const { &#ms::compact_bits([#(#discriminants),*]) }),
        }
    }
}

/// The text of `name = "text"`; `None` for any other option.
fn text(meta: &ParseNestedMeta<'_>) -> syn::Result<Option<String>> {
    if !meta.input.peek(syn::Token![=]) {
        return Ok(None);
    }

    Ok(match meta.value()?.parse()? {
        Expr::Lit(ExprLit {
            lit: Lit::Str(text),
            ..
        }) => Some(text.value()),
        _ => None,
    })
}
