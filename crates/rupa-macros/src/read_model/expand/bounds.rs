//! The bounds the generated impls of a generic model carry.

use quote::quote;
use syn::spanned::Spanned;

use crate::column::{bound_at, field_column};
use crate::model::mentions_param;
use crate::read_model::parse::{FieldKind, ReadModel};

use super::joins::part_type;

impl ReadModel {
    /// The struct's generics, each type parameter `'static` (as a
    /// [`Part`] is), each column field whose type mentions one bounded to
    /// read its column (`ReadAs`, through the table's `FieldColumn`
    /// projection), and each such joined or `#[loaded]` field bounded to be
    /// a `Part`. The table such a part reads is the struct's to declare
    /// (`where A: Part<Base = Author>`): a generic `#[loaded]` child's
    /// `filter` and `order_by` read that table's columns.
    pub(in crate::read_model) fn bounded(&self) -> syn::Generics {
        let ms = &self.ms;
        let mut generics = self.generics.clone();
        let mut bounds: Vec<syn::WherePredicate> = self
            .params
            .iter()
            .map(|param| syn::parse_quote!(#param: 'static))
            .collect();

        for field in &self.fields {
            let ty = &field.ty;

            if !mentions_param(ty, &self.params) {
                continue;
            }

            match &field.kind {
                FieldKind::Base { column } => {
                    let base = &self.base;
                    let projection = field_column(ms, &quote!(#base), column);

                    bounds.push(bound_at(
                        ty.span(),
                        quote!(#projection::Column: #ms::ReadAs<#ty>),
                    ));
                }
                FieldKind::From { table, column, .. } => {
                    let projection = field_column(ms, &quote!(#table), column);

                    bounds.push(bound_at(
                        ty.span(),
                        quote!(#projection::Column: #ms::ReadAs<#ty>),
                    ));
                }
                FieldKind::Join { .. } => {
                    let part = part_type(field);

                    bounds.push(bound_at(ty.span(), quote!(#part: #ms::Part)));
                }
                FieldKind::Loaded(spec) => {
                    let child = &spec.child;

                    bounds.push(bound_at(
                        ty.span(),
                        quote!(#child: #ms::Part + ::core::marker::Send),
                    ));
                }
                FieldKind::Aggregate { .. } => {}
            }
        }

        generics.make_where_clause().predicates.extend(bounds);
        generics
    }
}
