//! The const checks of a write, mostly of the joined fields with `insert` or
//! `update`: that it has one value, and one only, for each column that refers
//! to a joined row, and for each column a list fills.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::Ident;

use crate::capability::required_check;
use crate::model::{field_name, mentions_param};
use crate::read_model::parse::{ReadModel, WriteKeyword};

use super::checks::{Checks, assertion};
use super::field::BaseField;
use super::flat::WriteKind;
use super::joined::WrittenJoin;

/// The joined rows a write inserts, for its checks.
struct Inserted<'m> {
    /// Each joined field with `insert`, and the span of that option.
    joins: Vec<(WrittenJoin<'m>, Span)>,
    /// The link of each of `joins`.
    links: Vec<TokenStream>,
    /// The constant expression of the base's columns.
    columns: TokenStream,
}

/// A column of the base that a write has a value for without a joined row: a
/// field of the model, or what its parent supplies.
struct Provided {
    name: String,
    span: Span,
    /// Whether it is part of the model's key.
    is_key: bool,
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
        let inserted = self.inserted_joins();
        let supplied = parent.iter().map(|column| Provided {
            name: field_name(column),
            span: column.span(),
            is_key: false,
        });
        let provided: Vec<_> = held(fields).chain(supplied).collect();
        let names = provided.iter().map(|column| &column.name);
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
            self.one_value_checks(&inserted, n, &provided, WriteKind::Insert, &mut checks);
            self.whole_check(&inserted, n, &mut checks);
            self.null_check(&inserted, n, &mut checks);
        }

        for join in self.written_joins() {
            if let (None, Some(at)) = (join.writes.insert, join.writes.update) {
                self.held_check(&inserted, &join, at, &provided, &mut checks);
            }
        }

        self.filled_checks(&mut checks);

        checks
    }

    /// The checks of the new joined rows that an update of the model, which
    /// holds `fields`, inserts. Those that are items stand beside the model's
    /// insert already, if it has one.
    pub(super) fn new_row_checks(&self, fields: &[BaseField<'_>]) -> Checks {
        let inserted = self.inserted_joins();
        let provided: Vec<_> = held(fields).collect();
        let mut checks = Checks::default();

        for n in 0..inserted.joins.len() {
            self.one_value_checks(&inserted, n, &provided, WriteKind::Update, &mut checks);
            self.whole_check(&inserted, n, &mut checks);
        }

        if self.writes.has(WriteKeyword::Insert) {
            checks.items = TokenStream::new();
        }

        checks
    }

    fn inserted_joins(&self) -> Inserted<'_> {
        let (ms, base) = (&self.ms, &self.base);
        let joins: Vec<_> = self
            .written_joins()
            .filter_map(|join| join.writes.insert.map(|at| (join, at)))
            .collect();

        Inserted {
            links: joins
                .iter()
                .map(|(join, at)| self.link(join, *at))
                .collect(),
            joins,
            columns: quote!(<#base as #ms::Relation>::COLUMNS),
        }
    }

    /// Checks that nothing else gives a value for the columns that refer to
    /// the `n`th row that `kind` inserts: neither the fields and columns
    /// `provided`, each reported at its span, nor an earlier joined row. An
    /// update never changes a key, so there one of its columns can't refer to
    /// such a row at all.
    fn one_value_checks(
        &self,
        inserted: &Inserted<'_>,
        n: usize,
        provided: &[Provided],
        kind: WriteKind,
        checks: &mut Checks,
    ) {
        let (ms, columns) = (&self.ms, &inserted.columns);
        let ((join, at), link) = (&inserted.joins[n], &inserted.links[n]);
        let ident = join.ident;
        let statement = match kind {
            WriteKind::Insert => "insert",
            WriteKind::Update => "update",
        };

        for Provided { name, span, is_key } in provided {
            let message = match (kind, is_key) {
                (WriteKind::Update, true) => format!(
                    "`{name}` is part of the key, which an update never changes, but it refers to \
                     the row of `{ident}`, whose `insert` supplies it: drop that `insert`",
                ),
                _ => format!(
                    "`{name}` refers to the row of `{ident}`, whose `insert` supplies it, so an \
                     {statement} has two values for it: drop one of them",
                ),
            };
            let is_free = quote!(!#ms::links_supply(#link, #columns, #name));

            checks.add(self.is_generic(join), assertion(*span, &is_free, &message));
        }

        for ((earlier, _), other) in inserted.joins[..n].iter().zip(&inserted.links) {
            let message = format!(
                "`{}` and `{ident}` are joined by the same column, so an {statement} has two \
                 values for it: drop `insert` from one of them",
                earlier.ident,
            );
            let is_free = quote!(!#ms::links_overlap(#link, #other));

            checks.add(
                self.is_generic(join) || self.is_generic(earlier),
                assertion(*at, &is_free, &message),
            );
        }
    }

    /// Checks that the `n`th inserted row is whole without a parent.
    fn whole_check(&self, inserted: &Inserted<'_>, n: usize, checks: &mut Checks) {
        let ms = &self.ms;
        let (join, at) = &inserted.joins[n];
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
    }

    /// Checks that an insert can leave out the `n`th inserted row if its field
    /// says so.
    fn null_check(&self, inserted: &Inserted<'_>, n: usize, checks: &mut Checks) {
        let (ms, columns) = (&self.ms, &inserted.columns);
        let ((join, at), link) = (&inserted.joins[n], &inserted.links[n]);
        let ident = join.ident;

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
        provided: &[Provided],
        checks: &mut Checks,
    ) {
        let ms = &self.ms;
        let Inserted {
            joins,
            links,
            columns,
        } = inserted;
        let link = self.link(join, at);
        let names = provided.iter().map(|column| &column.name);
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

/// The columns of the base that `fields` hold.
fn held(fields: &[BaseField<'_>]) -> impl Iterator<Item = Provided> {
    fields.iter().map(|f| Provided {
        name: f.name(),
        span: f.column.span(),
        is_key: f.field.id.is_some(),
    })
}
