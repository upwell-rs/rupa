//! A `#[loaded]` field: the statement that reads its children, and where
//! they are put.

use std::collections::BTreeSet;

use proc_macro2::{Ident, Span};
use quote::{quote, quote_spanned};
use syn::Type;
use syn::spanned::Spanned;

use crate::model::mentions_param;
use crate::query::{Ctx, Fields, order_key};
use crate::read_model::parse::{Loaded, ModelField, ReadModel};

use super::Emitted;

impl ReadModel {
    /// A `#[loaded]` field: decoded empty, then filled by [`Part::LOADS`]
    /// with the children its relation, filter and order select.
    pub(super) fn loaded(
        &self,
        field: &ModelField,
        spec: &Loaded,
        out: &mut Emitted,
    ) -> syn::Result<()> {
        let ms = &self.ms;
        let base = &self.base;
        let ident = &field.ident;
        let Loaded {
            span,
            via,
            filter,
            order_by,
            limit,
            child,
            one,
            ..
        } = spec;
        let link = match via {
            Some(rel) => quote_spanned! {rel.span()=>
                #ms::link_via::<<#child as #ms::Part>::Base, #base, _>(#rel())
            },
            None => quote_spanned! {*span=>
                #ms::link::<<#child as #ms::Part>::Base, #base, _>()
            },
        };
        let generic = mentions_param(child, &self.params);
        let base_of: Type = syn::parse_quote_spanned!(child.span()=> <#child as #ms::Part>::Base);
        let mut ctx = Ctx {
            ms,
            fields: Fields::Entity(match generic {
                true => &base_of,
                false => child,
            }),
            params: None,
            used: BTreeSet::new(),
            output: None,
            paths: true,
            params_refused: Some(
                "a `#[loaded]` filter takes no parameters: compare the columns with literals",
            ),
            slots: false,
        };
        let mut rows = match generic {
            true => quote_spanned!(child.span()=> #ms::ModelSelect::<#child>::new()),
            false => quote_spanned!(child.span()=> #ms::select::<#child>()),
        };

        if let Some(filter) = filter {
            let cond = ctx.cond(filter)?;

            rows = quote!(#ms::QueryFilter::query_filter(#rows, #cond));
        }

        ctx.output = Some(match generic {
            true => quote!(#base_of),
            false => quote!(#child),
        });
        rows = quote!(<#child as #ms::RowsOf<_>>::rows(#rows));

        for key in order_by {
            let column = order_key(&mut ctx, key)?;
            let dir = match key.desc {
                true => quote!(desc),
                false => quote!(asc),
            };

            rows = quote_spanned! {key.field.span()=>
                #ms::SortRows::sort_rows(#rows, {
                    #[allow(unused_imports)]
                    use #ms::ExprOps as _;
                    #column.#dir()
                })
            };
        }

        let limit = match limit {
            Some(n) => quote_spanned!(n.span()=> #ms::Option::Some(#n)),
            None => quote!(#ms::Option::None),
        };
        let (parent, children) = (
            Ident::new("parent", Span::mixed_site()),
            Ident::new("children", Span::mixed_site()),
        );
        let place = match one {
            true => quote!(#ms::one_child(#children)?),
            false => quote!(#children),
        };

        out.reads.push(quote_spanned! {ident.span()=>
            #ident: ::core::default::Default::default()
        });
        out.loads.push(quote_spanned! {*span=>
            &#ms::Loaded::<Self, #child>::new(
                || #link,
                || -> #ms::Query<#ms::Vec<#child>> { #ms::FinishRows::<#child>::finish(#rows) },
                #limit,
                |#parent: &mut Self, #children: #ms::Vec<#child>| {
                    #parent.#ident = #place;

                    #ms::Result::Ok(())
                },
            )
        });

        Ok(())
    }
}
