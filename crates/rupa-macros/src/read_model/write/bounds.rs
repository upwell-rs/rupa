//! What writing the rows nested in a model needs of the types that mention a
//! type parameter: those of the `#[loaded]` lists and of the joined fields.

use proc_macro2::Span;
use quote::quote;
use syn::{Generics, Type, WherePredicate};

use crate::column::bound_at;
use crate::model::mentions_param;
use crate::read_model::parse::{FieldWrites, ReadModel};

use super::flat::WriteKind;

impl ReadModel {
    /// The struct's generics as its `Part` impl bounds them, and what writing
    /// the lists of children that mention a type parameter, and such joined
    /// rows, needs for `kind`.
    pub(super) fn child_bounds(&self, kind: WriteKind) -> Generics {
        let ms = &self.ms;
        let mut generics = self.bounded();
        let lists = self.written_lists();
        let predicates = lists
            .iter()
            .filter(|list| mentions_param(list.child, &self.params))
            .flat_map(|list| {
                let child = list.child;
                let FieldWrites {
                    insert,
                    update,
                    delete,
                } = *list.writes;
                let inserts = insert
                    .into_iter()
                    .flat_map(|span| self.insert_bounds(child, span));
                let keyed = |span| self.keyed_bound(child, span);
                let bounds: Vec<WherePredicate> = match kind {
                    WriteKind::Insert => inserts.collect(),
                    WriteKind::Update => {
                        let base = quote!(<#child as #ms::Part>::Base);

                        inserts
                            .chain(insert.map(keyed))
                            .chain(update.map(|span| self.update_bound(child, span)))
                            .chain(update.map(keyed))
                            .chain(delete.map(keyed))
                            .chain(delete.map(|span| bound_at(span, quote!(#base: #ms::CanDelete))))
                            .collect()
                    }
                };

                bounds
            });

        generics
            .make_where_clause()
            .predicates
            .extend(predicates.chain(self.joined_bounds(kind)));

        generics
    }

    /// What inserting the rows that the model `nested` reads needs, located
    /// at the option `span`.
    fn insert_bounds(&self, nested: &Type, span: Span) -> [WherePredicate; 2] {
        let ms = &self.ms;
        let base = quote!(<#nested as #ms::Part>::Base);

        [
            bound_at(span, quote!(#nested: #ms::NestedInsert<#base>)),
            bound_at(span, quote!(#base: #ms::CanInsert)),
        ]
    }

    /// What telling the rows of the model `nested` apart by their keys needs,
    /// located at the option `span`.
    fn keyed_bound(&self, nested: &Type, span: Span) -> WherePredicate {
        let ms = &self.ms;

        bound_at(
            span,
            quote!(#nested: #ms::KeyedModel<<#nested as #ms::Part>::Base>),
        )
    }

    /// What updating the rows that the model `nested` reads needs, located
    /// at the option `span`.
    fn update_bound(&self, nested: &Type, span: Span) -> WherePredicate {
        let ms = &self.ms;

        bound_at(
            span,
            quote!(#nested: #ms::NestedUpdate<<#nested as #ms::Part>::Base>),
        )
    }

    /// What writing the joined rows whose model mentions a type parameter
    /// needs for `kind`.
    fn joined_bounds(&self, kind: WriteKind) -> Vec<WherePredicate> {
        self.written_joins()
            .filter(|join| mentions_param(join.part, &self.params))
            .flat_map(|join| {
                let part = join.part;
                let FieldWrites { insert, update, .. } = *join.writes;
                let inserted = insert
                    .into_iter()
                    .flat_map(|span| self.insert_bounds(part, span));
                let bounds: Vec<_> = match kind {
                    WriteKind::Insert => inserted.collect(),
                    WriteKind::Update => join
                        .writes
                        .span()
                        .map(|span| self.keyed_bound(part, span))
                        .into_iter()
                        .chain(update.map(|span| self.update_bound(part, span)))
                        .chain(inserted)
                        .collect(),
                };

                bounds
            })
            .collect()
    }
}
