//! The const checks of the joined fields with `insert` or `update`: that an
//! insert has one value, and one only, for each column that refers to a joined
//! row.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::Ident;

use crate::capability::required_check;
use crate::model::{field_name, mentions_param};
use crate::read_model::parse::ReadModel;

use super::field::BaseField;
use super::joined::WrittenJoin;

/// Const checks of a model. An item can't name a type parameter, so a check
/// that does is made inside the method that writes the model, where the
/// parameter is known.
#[derive(Default)]
pub(super) struct Checks {
    pub(super) items: TokenStream,
    pub(super) inline: TokenStream,
}

impl Checks {
    fn add(&mut self, is_generic: bool, check: TokenStream) {
        match is_generic {
            true => self.inline.extend(quote!(const { #check };)),
            false => self.items.extend(quote!(const _: () = #check;)),
        }
    }
}

/// The joined rows an insert writes first, for its checks.
struct Inserted<'m> {
    /// Each joined field with `insert`, and the span of that option.
    joins: Vec<(WrittenJoin<'m>, Span)>,
    /// The link of each of `joins`.
    links: Vec<TokenStream>,
    /// The constant expression of the base's columns.
    columns: TokenStream,
}

impl ReadModel {
    /// The checks of an insert of the model, which holds `fields` and gets
    /// `parent` from its parent; `span` is the model's `insert`.
    pub(super) fn insert_checks(
        &self,
        fields: &[BaseField<'_>],
        parent: &[Ident],
        span: Span,
    ) -> Checks {
        let (ms, base) = (&self.ms, &self.base);
        let joins: Vec<_> = self
            .written_joins()
            .filter_map(|join| join.writes.insert.map(|at| (join, at)))
            .collect();
        let inserted = Inserted {
            links: joins
                .iter()
                .map(|(join, at)| self.link(join, *at))
                .collect(),
            joins,
            columns: quote!(<#base as #ms::Relation>::COLUMNS),
        };
        let held = fields.iter().map(|f| (f.name(), f.column.span()));
        let supplied = parent.iter().map(|c| (field_name(c), c.span()));
        let provided: Vec<_> = held.chain(supplied).collect();
        let names = provided.iter().map(|(name, _)| name);
        let referred: Vec<_> = self
            .written_joins()
            .filter_map(|join| {
                let at = join.writes.insert.or(join.writes.update)?;

                Some(self.link(&join, at))
            })
            .collect();
        let mut checks = Checks {
            items: self.parent_columns(parent),
            inline: TokenStream::new(),
        };

        checks.add(
            self.written_joins().any(|join| self.is_generic(&join)),
            required_check(ms, base, names, &referred, span),
        );

        for n in 0..inserted.joins.len() {
            self.one_value_checks(&inserted, n, &provided, &mut checks);
            self.joined_row_checks(&inserted, n, &mut checks);
        }

        for join in self.written_joins() {
            if let (None, Some(at)) = (join.writes.insert, join.writes.update) {
                self.held_check(&inserted, &join, at, &provided, &mut checks);
            }
        }

        checks
    }

    /// Checks that nothing else gives a value for the columns that refer to
    /// the `n`th inserted row: neither the fields and columns `provided`, each
    /// reported at its span, nor an earlier joined row.
    fn one_value_checks(
        &self,
        inserted: &Inserted<'_>,
        n: usize,
        provided: &[(String, Span)],
        checks: &mut Checks,
    ) {
        let (ms, columns) = (&self.ms, &inserted.columns);
        let ((join, at), link) = (&inserted.joins[n], &inserted.links[n]);
        let ident = join.ident;

        for (column, span) in provided {
            let message = format!(
                "`{column}` refers to the row of `{ident}`, whose `insert` supplies it, so an \
                 insert has two values for it: drop one of them",
            );
            let is_free = quote!(!#ms::links_supply(#link, #columns, #column));

            checks.add(self.is_generic(join), assertion(*span, &is_free, &message));
        }

        for ((earlier, _), other) in inserted.joins[..n].iter().zip(&inserted.links) {
            let message = format!(
                "`{}` and `{ident}` are joined by the same column, so an insert has two values for \
                 it: drop `insert` from one of them",
                earlier.ident,
            );
            let is_free = quote!(!#ms::links_overlap(#link, #other));

            checks.add(
                self.is_generic(join) || self.is_generic(earlier),
                assertion(*at, &is_free, &message),
            );
        }
    }

    /// Checks that the `n`th inserted row can be missing if its field says
    /// so, and that it is whole without a parent.
    fn joined_row_checks(&self, inserted: &Inserted<'_>, n: usize, checks: &mut Checks) {
        let (ms, columns) = (&self.ms, &inserted.columns);
        let ((join, at), link) = (&inserted.joins[n], &inserted.links[n]);
        let (ident, part) = (join.ident, join.part);
        let joined = self.base_of(part, *at);
        let message = format!(
            "`{}` is only inserted under a parent, which supplies columns it lacks: a joined row \
             has none, so `{ident}` needs a model with a plain `insert`",
            part.to_token_stream(),
        );
        let is_whole = quote_spanned! {*at=>
            !<#part as #ms::NestedInsert<#joined>>::NEEDS_PARENT
        };

        checks.add(self.is_generic(join), assertion(*at, &is_whole, &message));

        if join.optional {
            let message = format!(
                "`insert` of `{ident}` writes `NULL` for `None`, but a column that refers to its \
                 row can't be `NULL`: make the field an `#[inner_join]` that is no `Option`",
            );
            let is_nullable = quote!(#ms::null_links(#link, #columns));

            checks.add(
                self.is_generic(join),
                assertion(*at, &is_nullable, &message),
            );
        }
    }

    /// Checks that an insert, which leaves the row of `join` alone, still
    /// writes which row that is. `at` is its `update`.
    fn held_check(
        &self,
        inserted: &Inserted<'_>,
        join: &WrittenJoin<'_>,
        at: Span,
        provided: &[(String, Span)],
        checks: &mut Checks,
    ) {
        let ms = &self.ms;
        let Inserted {
            joins,
            links,
            columns,
        } = inserted;
        let link = self.link(join, at);
        let names = provided.iter().map(|(name, _)| name);
        let message = format!(
            "an insert would lose which row `{}` holds: `update` writes nothing then, and the \
             model has no field for the column that refers to the row; add one, or `insert`",
            join.ident,
        );
        let is_held = quote! {
            #ms::holds_links(#link, #columns, &[#(#names),*], &[#(#links),*])
        };

        checks.add(
            self.is_generic(join) || joins.iter().any(|(join, _)| self.is_generic(join)),
            assertion(at, &is_held, &message),
        );
    }

    /// Whether the joined model mentions a type parameter.
    fn is_generic(&self, join: &WrittenJoin<'_>) -> bool {
        mentions_param(join.part, &self.params)
    }
}

/// The const expression that panics with `message`, at `span`, unless `holds`.
fn assertion(span: Span, holds: &TokenStream, message: &str) -> TokenStream {
    quote_spanned!(span=> ::core::assert!(#holds, "{}", #message))
}
