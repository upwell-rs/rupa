//! The rows of the `#[loaded]` fields with `insert`, `update` or `delete`:
//! what a model adds to the write graph after its own row, the bounds that
//! needs, and the checks of the options.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Generics, Ident, Index, Path, Type, WherePredicate};

use crate::column::bound_at;
use crate::model::mentions_param;
use crate::read_model::parse::{FieldKind, FieldWrites, ReadModel, WriteKeyword};

use super::checks::{Checks, assertion};
use super::field::BaseField;
use super::flat::WriteKind;

/// A `#[loaded]` field whose rows are written; `at` is its place in
/// `Part::LOADS`, among all `#[loaded]` fields.
struct WrittenList<'m> {
    at: Index,
    ident: &'m Ident,
    child: &'m Type,
    /// The relation the field names, when the child has several to the model.
    via: Option<&'m Path>,
    writes: &'m FieldWrites,
}

/// The function of the runtime that writes a list, each with the option that
/// asks for it.
#[derive(Clone, Copy)]
enum Writes {
    Insert(Span),
    InsertNew(Span),
    Update(Span),
    Save(Span),
    Delete(Span),
}

impl Writes {
    fn function(self) -> (&'static str, Span) {
        match self {
            Self::Insert(span) => ("insert_children", span),
            Self::InsertNew(span) => ("insert_new_children", span),
            Self::Update(span) => ("update_children", span),
            Self::Save(span) => ("save_children", span),
            Self::Delete(span) => ("delete_children", span),
        }
    }
}

impl ReadModel {
    /// Whether the model writes rows besides its own.
    pub(super) fn writes_children(&self) -> bool {
        !self.written_lists().is_empty() || self.written_joins().next().is_some()
    }

    /// Refuses a field's option that the model's own options never run.
    pub(super) fn options_run(&self) -> syn::Result<()> {
        let lists = self.written_lists();
        let lists = lists
            .iter()
            .map(|list| (list.ident, list.writes, &[WriteKeyword::Insert][..]));
        let either = &[WriteKeyword::Insert, WriteKeyword::Update][..];
        let joins = self
            .written_joins()
            .map(|join| (join.ident, join.writes, either));

        for (ident, writes, inserting) in lists.chain(joins) {
            let FieldWrites {
                insert,
                update,
                delete,
            } = *writes;
            let options = [
                ("insert", insert, inserting),
                ("update", update, &[WriteKeyword::Update]),
                ("delete", delete, &[WriteKeyword::Update]),
            ];

            for (option, span, needed) in options {
                let runs = needed.iter().any(|keyword| self.writes.has(*keyword));

                if let Some(span) = span.filter(|_| !runs) {
                    let needed: Vec<_> = needed.iter().map(|k| format!("`{k}`")).collect();

                    return Err(syn::Error::new(
                        span,
                        format!(
                            "`{option}` of `{ident}` never runs without {} on the model: add it to \
                             `#[model(..)]`",
                            needed.join(" or "),
                        ),
                    ));
                }
            }
        }

        Ok(())
    }

    /// What inserts the lists under the model's new row, `node`.
    pub(super) fn child_inserts(&self) -> TokenStream {
        self.written_lists()
            .iter()
            .filter_map(|list| {
                Some(self.write_list(list, Writes::Insert(list.writes.insert?), None))
            })
            .collect()
    }

    /// What writes the lists of the model's stored row, `node`: the
    /// deletions of every list first, so that a unique value freed from one
    /// can be used again in another, and a row added to one is not deleted
    /// by another.
    pub(super) fn child_updates(&self) -> TokenStream {
        let lists = self.written_lists();
        let deletes = lists.iter().filter_map(|list| {
            let writes = Writes::Delete(list.writes.delete?);
            let beside = lists
                .iter()
                .filter(|other| other.at != list.at)
                .map(|other| self.listed_beside(list, other))
                .chain(self.joined_beside(&self.base_of(list.child, list.writes.delete?)));

            Some(self.write_list(list, writes, Some(quote!([#(#beside),*]))))
        });
        let rest = lists.iter().map(|list| {
            let writes = match (list.writes.insert, list.writes.update) {
                (Some(span), Some(_)) => Some(Writes::Save(span)),
                (Some(span), None) => Some(Writes::InsertNew(span)),
                (None, Some(span)) => Some(Writes::Update(span)),
                (None, None) => None,
            };

            writes.map(|writes| self.write_list(list, writes, None))
        });

        quote!(#(#deletes)* #(#rest)*)
    }

    /// The checks of an update of the model, which holds `fields`: those of
    /// its new joined rows, the [`new_key_check`](Self::new_key_check) of each
    /// list with `insert`, and the [`filled_check`](Self::filled_check) of
    /// each list whose check is no item of the model's insert.
    pub(super) fn update_checks(&self, fields: &[BaseField<'_>]) -> Checks {
        let mut checks = self.new_row_checks(fields);

        for list in self.written_lists() {
            let is_generic = mentions_param(list.child, &self.params);
            let is_left = is_generic || list.writes.insert.is_none();
            let filled = self.filled_check(&list).filter(|_| is_left);

            for check in self.new_key_check(&list).into_iter().chain(filled) {
                checks.add(is_generic, check);
            }
        }

        checks
    }

    /// Adds the [`filled_check`](Self::filled_check) of each list with
    /// `insert` to `checks`.
    pub(super) fn filled_checks(&self, checks: &mut Checks) {
        for list in self.written_lists() {
            if let (Some(_), Some(check)) = (list.writes.insert, self.filled_check(&list)) {
                checks.add(mentions_param(list.child, &self.params), check);
            }
        }
    }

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
    pub(super) fn insert_bounds(&self, nested: &Type, span: Span) -> [WherePredicate; 2] {
        let ms = &self.ms;
        let base = quote!(<#nested as #ms::Part>::Base);

        [
            bound_at(span, quote!(#nested: #ms::NestedInsert<#base>)),
            bound_at(span, quote!(#base: #ms::CanInsert)),
        ]
    }

    /// What telling the rows of the model `nested` apart by their keys needs,
    /// located at the option `span`.
    pub(super) fn keyed_bound(&self, nested: &Type, span: Span) -> WherePredicate {
        let ms = &self.ms;

        bound_at(
            span,
            quote!(#nested: #ms::KeyedModel<<#nested as #ms::Part>::Base>),
        )
    }

    /// What updating the rows that the model `nested` reads needs, located
    /// at the option `span`.
    pub(super) fn update_bound(&self, nested: &Type, span: Span) -> WherePredicate {
        let ms = &self.ms;

        bound_at(
            span,
            quote!(#nested: #ms::NestedUpdate<<#nested as #ms::Part>::Base>),
        )
    }

    fn written_lists(&self) -> Vec<WrittenList<'_>> {
        self.fields
            .iter()
            .filter_map(|field| match &field.kind {
                FieldKind::Loaded(spec) => Some((&field.ident, spec)),
                _ => None,
            })
            .enumerate()
            .filter(|(_, (_, spec))| spec.writes.span().is_some())
            .map(|(at, (ident, spec))| WrittenList {
                at: Index::from(at),
                ident,
                child: &spec.child,
                via: spec.via.as_ref(),
                writes: &spec.writes,
            })
            .collect()
    }

    /// The call that writes `list` under the row `node` of `graph`, with
    /// `beside` as its last argument if there is one.
    fn write_list(
        &self,
        list: &WrittenList<'_>,
        writes: Writes,
        beside: Option<TokenStream>,
    ) -> TokenStream {
        let ms = &self.ms;
        let (function, span) = writes.function();
        let function = Ident::new(function, span);
        let base = self.base_of(list.child, span);
        let rows = self.rows_of(list);

        let (graph, node) = (local("graph", span), local("node", span));

        quote_spanned!(span=> #ms::#function::<#base, Self, _>(#graph, #node, #rows, #beside)?;)
    }

    /// The rows `other` holds, for the deletion through `list`: none unless
    /// both are lists of one table, which only the runtime can tell.
    fn listed_beside(&self, list: &WrittenList<'_>, other: &WrittenList<'_>) -> TokenStream {
        let ms = &self.ms;
        let span = other.writes.span().unwrap_or(other.ident.span());
        let deleted = self.base_of(list.child, span);
        let base = self.base_of(other.child, span);
        let rows = self.rows_of(other);

        quote_spanned!(span=> #ms::listed_beside::<#deleted, #base, Self, _>(#rows)?)
    }

    /// The table of the rows `model` reads, located at the option `span`,
    /// where rustc then reports what the table or the model lacks for it.
    pub(super) fn base_of(&self, model: &Type, span: Span) -> TokenStream {
        let ms = &self.ms;

        located_at(quote!(<#model as #ms::Part>::Base), span)
    }

    /// The field that loads `list`, and its rows.
    fn rows_of(&self, list: &WrittenList<'_>) -> TokenStream {
        let (ms, at, ident) = (&self.ms, &list.at, list.ident);

        quote!(<Self as #ms::Part>::LOADS[#at], self.#ident.as_slice())
    }

    /// The assertion, located at `insert`, that an update of the model can
    /// tell which children are new: a key the database generates is an
    /// `Option`.
    fn new_key_check(&self, list: &WrittenList<'_>) -> Option<TokenStream> {
        let span = list.writes.insert?;
        let (ms, child) = (&self.ms, list.child);
        let message = format!(
            "on an update, `insert` adds the rows of `{}` whose generated key is `None`, but the \
             `#[id]` field of `{}` that holds it is no `Option`",
            list.ident,
            child.to_token_stream(),
        );

        let marks_new = quote_spanned! {span=>
            <#child as #ms::KeyedModel<<#child as #ms::Part>::Base>>::KEYS_MARK_NEW
        };

        Some(assertion(span, &marks_new, &message))
    }

    /// The assertion, located at `insert` or else `update`, that no row the
    /// child model of `list` inserts through a join supplies a column the
    /// list fills: the child's row would be inserted with two values for it,
    /// or moved to another parent by an update.
    fn filled_check(&self, list: &WrittenList<'_>) -> Option<TokenStream> {
        let span = list.writes.insert.or(list.writes.update)?;
        let (ms, base, child) = (&self.ms, &self.base, list.child);
        let child_base = self.base_of(child, span);
        let link = match list.via {
            Some(rel) => quote_spanned! {rel.span()=>
                #ms::list_link_via::<#child_base, #base, _>(#rel())
            },
            None => quote_spanned!(span=> #ms::list_link::<#child_base, #base, _>()),
        };
        let (ident, model) = (list.ident, child.to_token_stream());
        let conflict = match list.writes.insert {
            Some(_) => format!(
                "`insert` of `{ident}` fills the columns that refer to this row, and `{model}` \
                 fills one of them too, with the row it inserts through a join, so an insert has \
                 two values for it",
            ),
            None => format!(
                "`update` of `{ident}` never changes the columns that refer to this row, but \
                 `{model}` changes one of them, with the row it inserts through a join",
            ),
        };
        let message = format!(
            "{conflict}: give the list a child model whose join has no `insert`, such as one with \
             `update` only or none",
        );
        let is_free = quote_spanned! {span=>
            !#ms::joins_fill(#link, <#child as #ms::Part>::JOINED_LINKS)
        };

        Some(assertion(span, &is_free, &message))
    }
}

/// The local `name` of the generated method, reported at `span`. It takes no
/// hygiene from `span`, which is a token of the user's: one a `macro_rules!`
/// macro passed on can't see the method's locals.
pub(super) fn local(name: &str, span: Span) -> Ident {
    Ident::new(name, Span::call_site().located_at(span))
}

/// `tokens`, resolving as they did and reported at `span`.
fn located_at(tokens: TokenStream, span: Span) -> TokenStream {
    tokens
        .into_iter()
        .map(|mut token| {
            if let TokenTree::Group(group) = &token {
                let inner = located_at(group.stream(), span);

                token = TokenTree::Group(proc_macro2::Group::new(group.delimiter(), inner));
            }

            token.set_span(token.span().located_at(span));

            token
        })
        .collect()
}
