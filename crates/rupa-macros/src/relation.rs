//! The items of a declared relation of an entity: what a
//! `#[column(references = ..)]` field and a `#[foreign_key]` generate.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{DeriveInput, Ident, LitStr};

use crate::model;

/// A `#[column(references = Target)]` field: a type check, a marker type, the
/// two `JoinTo` impls (this entity joined onto `Target`, and the reverse), and
/// the relation accessor (`relation = name`, or the field name without `_id`).
/// A name that would be a keyword, such as `type` from `type_id`, is refused.
pub(crate) fn relation(
    ms: &TokenStream,
    input: &DeriveInput,
    f: &model::Field,
    target: &syn::Path,
) -> syn::Result<TokenStream> {
    let (ty, column, ident) = (&f.ty, &f.column, &input.ident);
    let derived;
    let name = match &f.relation {
        Some(name) => name,
        None => {
            let base = f
                .name
                .strip_suffix("_id")
                .filter(|b| !b.is_empty())
                .unwrap_or(&f.name);

            syn::parse_str::<Ident>(base).map_err(|_| {
                syn::Error::new(
                    f.ident.span(),
                    format!(
                        "the relation accessor would be named `{base}`, a keyword; \
                         name it: `#[column(references = .., relation = name)]`"
                    ),
                )
            })?;

            derived = Ident::new(base, f.ident.span());

            &derived
        }
    };
    let span = target.span();

    Ok(relation_items(
        ms,
        input,
        &Relation {
            name,
            through: &f.name,
            target,
            columns: vec![column],
            check: quote_spanned! {span=>
                fn check<F: #ms::RefersTo<<#target as #ms::Referenced>::Id>>() {}
                let _ = check::<#ty>;
            },
            forward: quote_spanned! {span=>
                #ms::relation_on(
                    #ms::ColumnRef::of(new, #column),
                    <#ident as #ms::Relation>::COLUMNS,
                    earlier,
                    <#target as #ms::Relation>::ID_COLUMNS,
                )
            },
            reverse: quote_spanned! {span=>
                #ms::relation_on(
                    #ms::ColumnRef::of(earlier, #column),
                    <#ident as #ms::Relation>::COLUMNS,
                    new,
                    <#target as #ms::Relation>::ID_COLUMNS,
                )
            },
        },
    ))
}

/// A declared relation of an entity onto `target`: its accessor `name`, the
/// fields it goes `through` (for the docs) and their `columns`, the type
/// check of those fields, and the `ON` conditions joining forward (`new`
/// holds the reference) and in reverse (`earlier` holds it).
pub(crate) struct Relation<'a> {
    pub(crate) name: &'a Ident,
    pub(crate) through: &'a str,
    pub(crate) target: &'a syn::Path,
    pub(crate) columns: Vec<&'a LitStr>,
    pub(crate) check: TokenStream,
    pub(crate) forward: TokenStream,
    pub(crate) reverse: TokenStream,
}

/// The items of a declared relation: the type check, a marker type, the two
/// `JoinTo` impls (this entity joined onto the target, and the reverse), and
/// the relation accessor.
pub(crate) fn relation_items(
    ms: &TokenStream,
    input: &DeriveInput,
    relation: &Relation<'_>,
) -> TokenStream {
    let (ident, vis) = (&input.ident, &input.vis);
    let Relation {
        name,
        through,
        target,
        columns,
        check,
        forward,
        reverse,
    } = relation;
    let marker = format_ident!("__RupaRel{}_{}", ident, name);
    let doc = format!("The relation through `{through}`, for `join::<..>().inner_via(..)`.");
    let span = target.span();
    let count = columns.len();
    let columns = quote!(&[#(#columns),*]);
    let ids = quote!(<#target as #ms::Relation>::ID_COLUMNS);

    quote_spanned! {span=>
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #vis struct #marker;

        const _: () = {
            #check
        };

        impl #ms::RelationKey for #marker {
            const EDGE: #ms::RelationEdge = #ms::RelationEdge::new(
                <#ident as #ms::Relation>::TABLE,
                #columns,
                <#target as #ms::Relation>::TABLE,
                #ids,
            );
        }

        impl #ms::JoinTo<#target, #ms::Fwd, #marker> for #ident {
            const LINK: &'static [(&'static str, &'static str)] =
                &#ms::relation_link::<#count>(#columns, #ids);

            fn on(new: #ms::SourceId, earlier: #ms::SourceId) -> #ms::ExprNode {
                #forward
            }
        }

        impl #ms::JoinTo<#ident, #ms::Rev, #marker> for #target {
            const LINK: &'static [(&'static str, &'static str)] =
                &#ms::relation_link::<#count>(#ids, #columns);

            fn on(new: #ms::SourceId, earlier: #ms::SourceId) -> #ms::ExprNode {
                #reverse
            }
        }

        impl #ident {
            #[doc = #doc]
            #[allow(dead_code, reason = "a derived accessor exists for every relation, used or not")]
            #vis const fn #name() -> #ms::Rel<#marker> {
                #ms::Rel::new()
            }
        }
    }
}
