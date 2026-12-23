//! The impls `#[derive(EnumValue)]` writes.

use proc_macro2::{Literal, TokenStream};
use quote::{quote, quote_spanned};
use rupa_schema_syntax::{EnumLabel, EnumLabels};
use syn::DeriveInput;
use syn::ext::IdentExt as _;

use super::bits::BitMap;
use crate::model::support_path;

/// `EnumValue`, and with it `ScalarColumn` and `Comparable`.
///
/// A value's label is a constant, so writing one only picks it.
pub fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    let ms = support_path(&input)?;
    let EnumLabels { name, labels, .. } = EnumLabels::parse(&input)?;
    let ident = &input.ident;
    let rust_name = ident.unraw().to_string();
    let texts = labels.iter().map(|label| &label.text);
    let named = name.map(|pg| {
        let quoted = pg.quoted();
        let name = &pg.name;
        let schema = match &pg.schema {
            Some(schema) => quote!(#ms::Option::Some(#schema)),
            None => quote!(#ms::Option::None),
        };

        quote!(.named(#ms::TypeName::new(#schema, #name, #quoted)))
    });
    let bits = BitMap::parse(&input.attrs).bits(&ms, labels.iter().map(|label| &label.variant));
    let numbered = || {
        labels
            .iter()
            .zip(0..)
            .map(|(EnumLabel { variant, .. }, i)| {
                let position = Literal::u32_unsuffixed(i);

                (variant, position)
            })
    };
    let to_label = numbered().map(|(variant, position)| {
        quote_spanned! {variant.span()=>
            Self::#variant => const { #ms::EnumLabel::new(<Self as #ms::EnumValue>::TYPE, #position) }
        }
    });
    let from_label = numbered().map(|(variant, position)| {
        quote_spanned!(variant.span()=> #position => #ms::Option::Some(Self::#variant))
    });

    Ok(quote! {
        #[automatically_derived]
        impl #ms::EnumValue for #ident {
            const NAME: &'static ::core::primitive::str = #rust_name;
            const TYPE: &'static #ms::CustomType =
                &#ms::CustomType::enumeration(&[#(#texts),*]).with_bits(#bits) #named;

            fn enum_label(&self) -> #ms::EnumLabel {
                match self {
                    #(#to_label,)*
                }
            }

            fn from_enum_label(label: #ms::EnumLabel) -> #ms::Option<Self> {
                match label.position() {
                    #(#from_label,)*
                    _ => #ms::Option::None,
                }
            }
        }

        #[automatically_derived]
        impl #ms::Comparable for #ident {}

        #[automatically_derived]
        impl #ms::FromRow for #ident {
            fn from_row(row: &dyn #ms::Row) -> #ms::Result<Self, #ms::ResultError> {
                #ms::scalar_row(row)
            }
        }

        #[automatically_derived]
        impl #ms::ArrayElement for #ident {}

        #[automatically_derived]
        impl #ms::ScalarColumn for #ident {
            type Base = Self;
            const SQL_TYPE: #ms::SqlType = #ms::SqlType::Custom(<Self as #ms::EnumValue>::TYPE);

            fn to_value(&self) -> #ms::Value {
                #ms::Value::Enum(#ms::EnumValue::enum_label(self))
            }

            fn from_value(value: #ms::Value) -> #ms::Result<Self, #ms::DecodeError> {
                #ms::EnumValue::decode(value)
            }

            fn to_value_ref(&self) -> #ms::ValueRef<'_> {
                #ms::ValueRef::Enum(#ms::EnumValue::enum_label(self))
            }
        }
    })
}
