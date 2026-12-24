//! The impls `#[derive(Composite)]` writes.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use rupa_schema_syntax::{CompositeField, CompositeFields};
use syn::DeriveInput;
use syn::ext::IdentExt as _;
use syn::spanned::Spanned as _;

use crate::model::support_path;

/// `Composite`, and with it `ScalarColumn`, `Comparable` and `FromRow`.
pub fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    let ms = support_path(&input)?;
    let CompositeFields { name, fields, .. } = CompositeFields::parse(&input)?;
    let ident = &input.ident;
    let rust_name = ident.unraw().to_string();
    let quoted = name.quoted();
    let pg_name = &name.name;
    let schema = match &name.schema {
        Some(schema) => quote!(#ms::Option::Some(#schema)),
        None => quote!(#ms::Option::None),
    };
    let declared = fields.iter().map(|CompositeField { ty, name, .. }| {
        quote_spanned! {ty.span()=>
            #ms::CompositeField::new(
                #name,
                <#ty as #ms::ScalarColumn>::SQL_TYPE,
                <#ty as #ms::ScalarColumn>::COLUMN_TYPE,
            )
        }
    });
    let optional = fields.iter().map(|CompositeField { ty, .. }| {
        quote_spanned! {ty.span()=>
            const _: () = ::core::assert!(
                <#ty as #ms::ScalarColumn>::NULLABLE,
                "a field of a `Composite` is an `Option`: PostgreSQL cannot make one NOT NULL",
            );
        }
    });
    let idents: Vec<_> = fields.iter().map(|field| &field.ident).collect();

    Ok(quote! {
        #(#optional)*

        #[automatically_derived]
        impl #ms::Composite for #ident {
            const NAME: &'static ::core::primitive::str = #rust_name;
            const TYPE: &'static #ms::CustomType = {
                const FIELDS: &[#ms::CompositeField] = &[#(#declared),*];
                const COMPOSITE: #ms::CustomType = #ms::CustomType::composite(
                    #ms::TypeName::new(#schema, #pg_name, #quoted),
                    FIELDS,
                );

                &COMPOSITE
            };

            fn to_composite(&self) -> #ms::CompositeValue {
                #ms::CompositeValue::new(
                    <Self as #ms::Composite>::TYPE,
                    #ms::Vec::from([#(#ms::ScalarColumn::to_value(&self.#idents)),*]),
                )
            }

            fn from_composite(
                value: #ms::CompositeValue,
            ) -> #ms::Result<Self, #ms::DecodeError> {
                let mut fields = value.into_fields();

                #ms::Result::Ok(Self {
                    #(#idents: fields.next_field()?,)*
                })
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
            const SQL_TYPE: #ms::SqlType = #ms::SqlType::Custom(<Self as #ms::Composite>::TYPE);

            fn to_value(&self) -> #ms::Value {
                #ms::Value::Composite(#ms::Composite::to_composite(self))
            }

            fn from_value(value: #ms::Value) -> #ms::Result<Self, #ms::DecodeError> {
                <Self as #ms::Composite>::decode(value)
            }

            fn into_value(self) -> #ms::Value {
                #ms::Value::Composite(#ms::CompositeValue::new(
                    <Self as #ms::Composite>::TYPE,
                    #ms::Vec::from([#(#ms::ScalarColumn::into_value(self.#idents)),*]),
                ))
            }
        }
    })
}
