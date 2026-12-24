//! The columns and values a model writes of its base, and the model as its
//! `Insertable` and `Updatable` shape.
//!
//! Which columns are generated is the base's to say, so the column lists are
//! constants computed from its `COLUMNS`. They depend on the base only and
//! sit beside the impl, where a generic model's parameters are out of the
//! way: array lengths can't use those.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;

use crate::capability::{BoundField, OptionField, bounded, encoded, write_key_fn};
use crate::column::{bound_at, field_column};
use crate::model::mentions_param;
use crate::read_model::parse::ReadModel;

use super::field::BaseField;

/// How a model is inserted.
#[derive(Clone, Copy)]
pub(super) enum InsertAs {
    /// On its own, or under a parent.
    Own,
    /// Only under a parent, which supplies columns the model lacks.
    Nested,
}

/// The statement a shape is for: a variant of the runtime's `WriteKind`.
#[derive(Clone, Copy)]
pub(super) enum WriteKind {
    Insert,
    Update,
}

impl ReadModel {
    /// What inserts the model: every column of the base it holds, but the
    /// generated ones. A model inserted as its [`Own`](InsertAs::Own) that
    /// writes no rows but its own is an `Insertable<Base>` too, and one that
    /// writes others an `InsertValue<Base>` of its own; one that only a parent
    /// completes is neither. `span` is the `insert` option, and `checks` are
    /// made where the model is inserted.
    pub(super) fn inserts(
        &self,
        fields: &[BaseField<'_>],
        inserted: InsertAs,
        checks: &TokenStream,
        span: Span,
    ) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let columns = self.written_columns(fields, WriteKind::Insert);
        let mut values = self.written_values(fields, WriteKind::Insert);
        let generics = self.written_bounds(fields, WriteKind::Insert);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let written = match inserted {
            InsertAs::Own
                if self
                    .written_joins()
                    .all(|join| join.writes.insert.is_none()) =>
            {
                Some(self.written_check(WriteKind::Insert, span))
            }
            InsertAs::Own | InsertAs::Nested => None,
        };
        let shape = match inserted {
            InsertAs::Own if !self.writes_children() => {
                let shape = quote! {
                    impl #impl_generics #ms::Insertable<#base> for #ident #ty_generics #where_clause {
                        const INSERT_COLUMNS: &'static [&'static str] = &__RUPA_COLUMNS;

                        fn insert_values(&self) -> impl ::core::iter::Iterator<Item = #ms::ValueRef<'_>> {
                            #values
                        }
                    }
                };

                values = quote!(<Self as #ms::Insertable<#base>>::insert_values(self));

                Some(shape)
            }
            InsertAs::Own => Some(self.insert_value(&generics, span)),
            InsertAs::Nested => None,
        };
        let graph = self.graph_insert(&generics, inserted, checks, values);

        quote! {
            const _: () = {
                #columns
                #written
                #shape
                #graph
            };
        }
    }

    /// `Updatable<Base>`, keyed by the `#[id]` fields: every column of the
    /// base the model holds, but the key and the generated ones. Each is
    /// set, a `None` to `NULL`. An unmet bound of the key is reported at
    /// `span`, the `update` option. A model that writes other rows too is no
    /// `Updatable`, but an `UpdateValue` of its own.
    pub(super) fn updatable(&self, fields: &[BaseField<'_>], span: Span) -> TokenStream {
        let (ms, base, ident) = (&self.ms, &self.base, &self.ident);
        let columns = self.written_columns(fields, WriteKind::Update);
        let written = self.written_check(WriteKind::Update, span);
        let values = self.written_values(fields, WriteKind::Update);
        let mut values = quote!(::core::iter::Iterator::map(#values, #ms::Option::Some));
        let generics = self.written_bounds(fields, WriteKind::Update);
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let checks = self.update_checks();
        let shape = if self.writes_children() {
            self.update_value(&generics)
        } else {
            let key = quote_spanned!(span=> type Key = #ms::Keyed<<#base as #ms::Entity>::Id>;);
            let write_key = write_key_fn(
                ms,
                std::iter::once(quote!(<Self as #ms::KeyedModel<#base>>::write_key(self, key)?;)),
            );
            let shape = quote! {
                impl #impl_generics #ms::Updatable<#base> for #ident #ty_generics #where_clause {
                    const SET_COLUMNS: &'static [&'static str] = &__RUPA_COLUMNS;

                    #key

                    #write_key

                    fn update_values(
                        &self,
                    ) -> impl ::core::iter::Iterator<Item = #ms::Option<#ms::ValueRef<'_>>> {
                        #values
                    }
                }
            };

            values = quote!(<Self as #ms::Updatable<#base>>::update_values(self));

            shape
        };
        let graph = self.graph_update(&generics, &checks.inline, values);
        let items = checks.items;

        quote! {
            const _: () = {
                #columns
                #written
                #items
                #shape
                #graph
            };
        }
    }

    /// The constants of a shape for `kind`: `__RUPA_WRITTEN`, which of
    /// `fields` it writes, and `__RUPA_COLUMNS`, the names of their columns.
    fn written_columns(&self, fields: &[BaseField<'_>], kind: WriteKind) -> TokenStream {
        let (ms, base) = (&self.ms, &self.base);
        let count = fields.len();
        let names = fields.iter().map(BaseField::name);
        let kind = match kind {
            WriteKind::Insert => quote!(#ms::WriteKind::Insert),
            WriteKind::Update => quote!(#ms::WriteKind::Update),
        };

        quote! {
            const __RUPA_FIELDS: [&'static str; #count] = [#(#names),*];
            const __RUPA_WRITTEN: [bool; #count] =
                #ms::written_fields(<#base as #ms::Relation>::COLUMNS, &__RUPA_FIELDS, #kind);
            const __RUPA_COLUMNS: [&'static str; #ms::count_written(&__RUPA_WRITTEN)] =
                #ms::written_columns(<#base as #ms::Relation>::COLUMNS, &__RUPA_FIELDS, &__RUPA_WRITTEN);
        }
    }

    /// The const check beside [`written_columns`](Self::written_columns),
    /// reported at `span`, the option, that a shape for `kind` writes a
    /// column: no database takes a statement without one.
    fn written_check(&self, kind: WriteKind, span: Span) -> TokenStream {
        let ms = &self.ms;
        let message = match kind {
            WriteKind::Insert => {
                "`insert` has no column to write: the model holds only columns the database \
                 generates"
            }
            WriteKind::Update => {
                "`update` has no column to set: the model holds only its key and columns the \
                 database generates"
            }
        };

        quote_spanned! {span=>
            const _: () = ::core::assert!(#ms::count_written(&__RUPA_WRITTEN) != 0, #message);
        }
    }

    /// An iterator over the values of the written ones of `fields`, encoded
    /// as the base stores them and borrowed from `self`. An update writes no
    /// key, so it has no value for one.
    fn written_values(&self, fields: &[BaseField<'_>], kind: WriteKind) -> TokenStream {
        let (ms, base) = (&self.ms, &self.base);
        let count = fields.len();
        let values = fields.iter().enumerate().map(|(n, f)| {
            let (fi, ty) = (&f.field.ident, &f.field.ty);
            let handle = self.typed_handle(&quote!(#base), f.column, ty);
            let value = quote!(&self.#fi);
            let value = match (f.field.id, kind) {
                (Some(_), WriteKind::Update) => return quote!(#ms::Option::None),
                (Some(_), WriteKind::Insert) => {
                    let generated = self.generated(f);

                    quote_spanned! {ty.span()=>
                        #ms::insert_key::<#ty, { #generated }, _>(&#handle, #value)
                    }
                }
                (None, _) => encoded(ms, &handle, ty.span(), ty, value),
            };

            quote!(__RUPA_WRITTEN[#n].then(|| #value))
        });

        quote!(#ms::written_values::<#count, { __RUPA_COLUMNS.len() }>([#(#values),*]))
    }

    /// The struct's generics, each written field whose type mentions a type
    /// parameter bounded to match its column: as a write shape's field is,
    /// or, for an `#[id]` field, to be the key's type or an `Option` of it,
    /// which an insert takes for a generated key only.
    fn written_bounds(&self, fields: &[BaseField<'_>], kind: WriteKind) -> syn::Generics {
        let (ms, base) = (&self.ms, &self.base);
        let values = fields.iter().filter(|f| f.field.id.is_none());
        let values = values.map(|f| BoundField {
            column: f.column,
            ty: &f.field.ty,
            id: false,
        });
        let start = match self.writes_children() {
            true => self.child_bounds(kind),
            false => self.generics.clone(),
        };
        let generics = bounded(ms, &start, base, values, OptionField::Nullable);

        self.key_bounds(generics, fields, kind)
    }

    /// `generics`, with each `#[id]` field whose type mentions a type
    /// parameter bounded as [`written_bounds`](Self::written_bounds) says.
    pub(super) fn key_bounds(
        &self,
        mut generics: syn::Generics,
        fields: &[BaseField<'_>],
        kind: WriteKind,
    ) -> syn::Generics {
        let (ms, base) = (&self.ms, &self.base);
        let keys = fields.iter().filter(|f| f.field.id.is_some());

        for f in keys.filter(|f| mentions_param(&f.field.ty, &self.params)) {
            let ty = &f.field.ty;
            let projection = field_column(ms, &quote!(#base), f.column);
            let bound = match kind {
                WriteKind::Insert => {
                    let generated = self.generated(f);

                    quote!(#projection::Column: #ms::InsertsKey<#ty, { #generated }>)
                }
                WriteKind::Update => quote!(#ty: #ms::KeyField<#projection::Value>),
            };
            let bound = bound_at(ty.span(), bound);

            generics.make_where_clause().predicates.push(bound);
        }

        generics
    }
}
