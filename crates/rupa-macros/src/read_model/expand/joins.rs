//! The joins: the global ones, the conditions every join is made on, and
//! the sources and tables they give the model.

use std::collections::BTreeSet;

use proc_macro2::{Ident, Literal, TokenStream};
use quote::{quote, quote_spanned};
use syn::Type;
use syn::spanned::Spanned;

use crate::model::option_inner;
use crate::query::{Ctx, Fields, JoinKind, JoinOn, JoinSpec, ModelScope, respan};
use crate::read_model::parse::{FieldKind, ModelField, ReadModel};

use super::{Emitted, Locals};

impl ReadModel {
    /// The first source of the joined fields: after the base and the
    /// global joins.
    pub(super) fn first_field_source(&self) -> u16 {
        1 + self.joins.len() as u16
    }

    /// The type of the earlier sources' handles, `Src<_, N>`, up to (not
    /// including) global join `n`, to find a declared relation onto them.
    pub(super) fn sources_before(&self, n: usize) -> TokenStream {
        let ms = &self.ms;
        let base = &self.base;
        let joins = self.joins[..n - 1].iter().enumerate().map(|(i, join)| {
            let (entity, at) = (&join.entity, Literal::u16_unsuffixed(i as u16 + 1));

            quote!(#ms::Src<#entity, #at>)
        });

        quote!((#ms::Src<#base, 0>, #(#joins,)*))
    }

    /// The rows of the base and the first `globals` global joins, an
    /// `Option` for a left join: where `#[from(Table::column)]` (with every
    /// global join) and a join condition find a table.
    pub(super) fn rows(&self, globals: usize) -> TokenStream {
        let ms = &self.ms;
        let base = &self.base;
        let joins = self.joins[..globals].iter().map(|join| {
            let entity = &join.entity;

            match join.kind {
                JoinKind::Inner => quote!(#entity),
                JoinKind::Left => quote!(#ms::Option<#entity>),
            }
        });

        quote!((#base, #(#joins,)*))
    }

    /// The tables a `#[query]` on the model finds by type: the rows of
    /// every global join, as [`rows`](Self::rows) has them, with `Aliased` for a global join that has an
    /// alias, reached through it instead.
    pub(super) fn tables(&self) -> TokenStream {
        let ms = &self.ms;
        let base = &self.base;
        let joins = self.joins.iter().map(|join| {
            let entity = &join.entity;

            match (&join.alias, join.kind) {
                (Some(_), _) => quote!(#ms::Aliased),
                (None, JoinKind::Inner) => quote!(#entity),
                (None, JoinKind::Left) => quote!(#ms::Option<#entity>),
            }
        });

        quote!((#base, #(#joins,)*))
    }

    /// The global joins: each one's join, and a handle field for an alias.
    pub(super) fn globals(&self, out: &mut Emitted) -> syn::Result<()> {
        let ms = &self.ms;
        let Locals {
            plan, base, left, ..
        } = Locals::new();

        for (i, join) in self.joins.iter().enumerate() {
            let JoinSpec {
                kind,
                entity,
                alias,
                on,
            } = join;
            let n = Literal::u16_unsuffixed(i as u16 + 1);
            let earlier = self.sources_before(i + 1);
            let on = self.on(
                on,
                self.scope(Joining::Global(i)),
                &earlier,
                &quote!(#entity),
                &quote!(_),
                &quote!(#n),
            )?;
            let kind_tokens = join_kind(ms, *kind);

            out.plans.push(quote_spanned! {entity.span()=>
                #plan.join::<#entity>(#base, #n, #kind_tokens, #left, #on);
            });

            if *kind == JoinKind::Inner {
                out.presence.push(quote!(1));
            }

            if let Some(alias) = alias {
                out.members.push(quote_spanned! {alias.span()=>
                    pub #alias: <#entity as #ms::Handles>::Fields
                });
                out.inits.push(quote_spanned! {alias.span()=>
                    #alias: <#entity as #ms::Handles>::fields(#ms::SourceId(#base.0 + #n))
                });
            }
        }

        Ok(())
    }

    /// The condition joining `entity`, source `n`, onto the `earlier`
    /// sources: the one written (`on`), or through the one declared
    /// relation, or the one `via` names. `direction` is `Rev` for a joined
    /// field, which is to-one: the earlier source holds the reference. A
    /// global join takes either (`_`).
    pub(super) fn on(
        &self,
        on: &JoinOn,
        scope: ModelScope<'_>,
        earlier: &TokenStream,
        entity: &TokenStream,
        direction: &TokenStream,
        n: &TokenStream,
    ) -> syn::Result<TokenStream> {
        let ms = &self.ms;

        Ok(match on {
            JoinOn::Expr(cond) => {
                let ident = &self.this;
                let mut ctx = Ctx {
                    ms,
                    fields: Fields::Model(scope),
                    params: None,
                    slots: false,
                    used: BTreeSet::new(),
                    output: None,
                    paths: false,
                    params_refused: None,
                };
                let span = cond.span();
                let cond = ctx.cond(cond)?;
                let checked = respan(ms, span);

                quote_spanned!(span=> #checked::join_on::<#ident, _>(#cond))
            }
            JoinOn::Via(rel) => quote_spanned! {rel.span()=>
                #ms::onto_via::<#earlier, #entity, _, #direction, _>(#rel(), #n)
            },
            JoinOn::Inferred => quote!(#ms::onto::<#earlier, #entity, _, #direction, _>(#n)),
        })
    }

    /// What the condition of the join `joining` reads: the base and the
    /// sources joined before it, and the one it joins. A global join's
    /// condition finds tables by type among the base and the global joins
    /// up to its own, and reads the aliases of those; a joined field's
    /// reads every global join, and the aliases of the global joins, the
    /// joined fields before it and its own. The aliases joined later are
    /// refused by name, rather than read before their join.
    pub(super) fn scope(&self, joining: Joining<'_>) -> ModelScope<'_> {
        let (globals, fields) = match joining {
            Joining::Global(i) => (i + 1, 0),
            Joining::Field(ident) => (
                self.joins.len(),
                self.joined_fields()
                    .position(|field| field == ident)
                    .map_or(0, |n| n + 1),
            ),
        };
        let aliases = self.joins[..globals]
            .iter()
            .filter_map(|join| join.alias.as_ref())
            .chain(self.joined_fields().take(fields));
        let later = self.joins[globals..]
            .iter()
            .filter_map(|join| join.alias.as_ref())
            .chain(self.joined_fields().skip(fields));

        ModelScope {
            model: &self.this,
            base: &self.base,
            rows: self.rows(globals),
            aliases: aliases.collect(),
            later: later.collect(),
        }
    }

    /// The names of the joined fields, in field order.
    fn joined_fields(&self) -> impl Iterator<Item = &Ident> {
        self.fields
            .iter()
            .filter(|field| matches!(field.kind, FieldKind::Join { .. }))
            .map(|field| &field.ident)
    }
}

/// The join whose condition is being lowered.
#[derive(Clone, Copy)]
pub(super) enum Joining<'a> {
    /// The global join at this index, source `index + 1`.
    Global(usize),
    /// The joined field of this name.
    Field(&'a Ident),
}

/// The entity or model a joined field holds: the field's type, or what
/// its `Option` holds.
pub(super) fn part_type(field: &ModelField) -> TokenStream {
    let ty: &Type = &field.ty;

    match option_inner(ty) {
        Some(inner) => quote!(#inner),
        None => quote!(#ty),
    }
}

pub(super) fn join_kind(ms: &TokenStream, kind: JoinKind) -> TokenStream {
    match kind {
        JoinKind::Inner => quote!(#ms::JoinKind::Inner),
        JoinKind::Left => quote!(#ms::JoinKind::Left),
    }
}
