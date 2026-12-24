//! The rows of the `#[loaded]` fields with `insert`, `update` or `delete`:
//! what a model adds to the write graph after its own row, the bounds that
//! needs, and the checks of the options.

use proc_macro2::{Span, TokenStream, TokenTree};
use quote::{ToTokens, quote, quote_spanned};
use syn::{Generics, Ident, Index, Type, WherePredicate};

use crate::column::bound_at;
use crate::model::mentions_param;
use crate::read_model::parse::{FieldKind, LoadedWrites, ReadModel, WriteKeyword};

use super::flat::WriteKind;

/// A `#[loaded]` field whose rows are written; `at` is its place in
/// `Part::LOADS`, among all `#[loaded]` fields.
struct WrittenList<'m> {
    at: Index,
    ident: &'m Ident,
    child: &'m Type,
    writes: &'m LoadedWrites,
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
        !self.written_lists().is_empty()
    }

    /// Refuses a field's option that the model's own options never run.
    pub(super) fn lists_run(&self) -> syn::Result<()> {
        for list in self.written_lists() {
            let LoadedWrites {
                insert,
                update,
                delete,
            } = *list.writes;
            let options = [
                ("insert", insert, WriteKeyword::Insert),
                ("update", update, WriteKeyword::Update),
                ("delete", delete, WriteKeyword::Update),
            ];

            for (option, span, needed) in options {
                if let Some(span) = span.filter(|_| !self.writes.has(needed)) {
                    return Err(syn::Error::new(
                        span,
                        format!(
                            "`{option}` of `{}` never runs without `{needed}` on the model: add it \
                             to `#[model(..)]`",
                            list.ident,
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
            .filter_map(|list| Some(self.write_list(list, Writes::Insert(list.writes.insert?))))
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

            Some(self.write_list(list, writes))
        });
        let rest = lists.iter().map(|list| {
            let check = self
                .new_key_check(list)
                .filter(|_| mentions_param(list.child, &self.params))
                .map(|check| quote!(const { #check };));
            let writes = match (list.writes.insert, list.writes.update) {
                (Some(span), Some(_)) => Some(Writes::Save(span)),
                (Some(span), None) => Some(Writes::InsertNew(span)),
                (None, Some(span)) => Some(Writes::Update(span)),
                (None, None) => None,
            };
            let writes = writes.map(|writes| self.write_list(list, writes));

            quote!(#check #writes)
        });

        quote!(#(#deletes)* #(#rest)*)
    }

    /// The [`new_key_check`](Self::new_key_check)s of the children that
    /// mention no type parameter, as items; the others are checked where the
    /// parameters are known.
    pub(super) fn new_key_checks(&self) -> TokenStream {
        self.written_lists()
            .iter()
            .filter(|list| !mentions_param(list.child, &self.params))
            .filter_map(|list| self.new_key_check(list))
            .map(|check| quote!(const _: () = #check;))
            .collect()
    }

    /// The struct's generics as its `Part` impl bounds them, and what writing
    /// the lists of children that mention a type parameter needs for `kind`.
    pub(super) fn child_bounds(&self, kind: WriteKind) -> Generics {
        let ms = &self.ms;
        let mut generics = self.bounded();
        let lists = self.written_lists();
        let predicates = lists
            .iter()
            .filter(|list| mentions_param(list.child, &self.params))
            .flat_map(|list| {
                let child = list.child;
                let base = quote!(<#child as #ms::Part>::Base);
                let LoadedWrites {
                    insert,
                    update,
                    delete,
                } = *list.writes;
                let inserts = insert.into_iter().flat_map(|span| {
                    [
                        bound_at(span, quote!(#child: #ms::NestedInsert<#base>)),
                        bound_at(span, quote!(#base: #ms::CanInsert)),
                    ]
                });
                let keyed = |span| bound_at(span, quote!(#child: #ms::KeyedModel<#base>));
                let bounds: Vec<WherePredicate> =
                    match kind {
                        WriteKind::Insert => inserts.collect(),
                        WriteKind::Update => inserts
                            .chain(insert.map(keyed))
                            .chain(update.map(|span| {
                                bound_at(span, quote!(#child: #ms::NestedUpdate<#base>))
                            }))
                            .chain(delete.map(keyed))
                            .chain(delete.map(|span| bound_at(span, quote!(#base: #ms::CanDelete))))
                            .collect(),
                    };

                bounds
            });

        generics.make_where_clause().predicates.extend(predicates);

        generics
    }

    fn written_lists(&self) -> Vec<WrittenList<'_>> {
        self.fields
            .iter()
            .filter_map(|field| match &field.kind {
                FieldKind::Loaded(spec) => Some((&field.ident, spec)),
                _ => None,
            })
            .enumerate()
            .filter(|(_, (_, spec))| spec.writes.any())
            .map(|(at, (ident, spec))| WrittenList {
                at: Index::from(at),
                ident,
                child: &spec.child,
                writes: &spec.writes,
            })
            .collect()
    }

    /// The call that writes `list` under the row `node` of `graph`. The
    /// children's table is located at the option, where rustc then reports
    /// what the table or the child's model lacks for it.
    fn write_list(&self, list: &WrittenList<'_>, writes: Writes) -> TokenStream {
        let ms = &self.ms;
        let WrittenList {
            at, ident, child, ..
        } = list;
        let (function, span) = writes.function();
        let function = Ident::new(function, span);
        let base = located_at(quote!(<#child as #ms::Part>::Base), span);
        let rows = quote!(<Self as #ms::Part>::LOADS[#at], self.#ident.as_slice());

        quote_spanned!(span=> #ms::#function::<#base, Self, _>(graph, node, #rows)?;)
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

        Some(quote_spanned! {span=>
            ::core::assert!(
                <#child as #ms::KeyedModel<<#child as #ms::Part>::Base>>::KEYS_MARK_NEW,
                "{}",
                #message,
            )
        })
    }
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
