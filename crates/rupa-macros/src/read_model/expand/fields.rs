//! What each field adds to the generated items: its handle, its columns
//! and its decoding.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;

use crate::model::{column_path, mentions_param};
use crate::query::{JoinKind, respan};
use crate::read_model::parse::{FieldKind, ModelField, ReadModel};

use super::joins::{Joining, join_kind, part_type};
use super::{Emitted, Locals};

impl ReadModel {
    /// One field's handle, columns and decoding; returns its width.
    pub(super) fn field(
        &self,
        field: &ModelField,
        offset: &TokenStream,
        start: &TokenStream,
        out: &mut Emitted,
    ) -> syn::Result<TokenStream> {
        let ms = &self.ms;
        let Locals {
            plan,
            base,
            left,
            row,
            at,
        } = Locals::new();
        let ModelField {
            vis,
            ident,
            ty,
            kind,
            ..
        } = field;

        Ok(match kind {
            FieldKind::Base { .. } | FieldKind::From { .. } => {
                let (table, column, source) = self.column_of(kind, &self.admits(field));

                self.column(field, &table, column, &source, offset, out);

                quote!(1)
            }
            FieldKind::Aggregate { function, arg } => {
                let arg = arg.as_deref().map(|arg| {
                    let (table, column, source) = self.column_of(arg, &quote!(#ms::Opt));

                    quote_spanned!(column.span()=> <#table as #ms::Handles>::fields(#source).#column)
                });
                let checked = respan(ms, ty.span());
                let param = match arg {
                    Some(_) => quote!(#base),
                    None => quote!(_),
                };
                let expr = quote_spanned! {ty.span()=>
                    |#param: #ms::SourceId| -> #ms::ExprNode {
                        #checked::aggregate_field::<#ty, _>(#checked::#function(#arg)).into_node()
                    }
                };

                out.members.push(quote_spanned! {ident.span()=>
                    #vis #ident: #ms::ModelAggregate<#ty>
                });
                out.inits.push(quote_spanned! {ident.span()=>
                    #ident: #ms::ModelAggregate::new(#base, #expr)
                });
                out.plans.push(quote! {
                    #plan.expr((#expr)(#base));
                });
                out.reads.push(quote_spanned! {ty.span()=>
                    #ident: <#ty as #ms::ScalarColumn>::from_value(
                        #row.get(#at + #offset, <#ty as #ms::ScalarColumn>::SQL_TYPE)?,
                    )?
                });

                quote!(1)
            }
            FieldKind::Join { kind, on, .. } => {
                let part = part_type(field);
                let optional = *kind == JoinKind::Left || field.optional();
                let source = quote!(#ms::SourceId(#base.0 + (#start)));
                let earlier = self.sources_before(self.joins.len() + 1);
                let on = self.on(
                    on,
                    self.scope(Joining::Field(ident)),
                    &earlier,
                    &quote!(<#part as #ms::Part>::Base),
                    &quote!(#ms::Rev),
                    start,
                )?;
                let kind_tokens = join_kind(ms, *kind);
                let is_left = *kind == JoinKind::Left;
                let presence =
                    optional.then(|| quote!(<#part as #ms::Part>::presence(#plan, #source);));

                if optional {
                    out.checks.push(quote_spanned! {ty.span()=>
                        <#part as #ms::Part>::PRESENT
                    });
                }

                out.checks.push(quote_spanned! {ty.span()=>
                    ::core::assert!(
                        <#part as #ms::Part>::LOADS.is_empty(),
                        "a joined field's model has `#[loaded]` fields, which load only for the rows a query returns",
                    )
                });

                out.members.push(quote_spanned! {ident.span()=>
                    #vis #ident: <#part as #ms::Part>::Fields
                });
                out.inits.push(quote_spanned! {ident.span()=>
                    #ident: <#part as #ms::Part>::fields(#source)
                });
                out.plans.push(quote_spanned! {ty.span()=>
                    #plan.join::<<#part as #ms::Part>::Base>(#base, #start, #kind_tokens, #left, #on);
                    #presence
                    <#part as #ms::Part>::plan(#plan, #source, #left || #is_left);
                });
                out.sources.push(quote!(<#part as #ms::Part>::SOURCES));

                if optional {
                    out.reads.push(quote_spanned! {ty.span()=>
                        #ident: match <#part as #ms::Part>::present(#row, #at + #offset)? {
                            true => #ms::Option::Some(<#part as #ms::Part>::read(
                                #row,
                                #at + #offset + <#part as #ms::Part>::PRESENCE,
                            )?),
                            false => #ms::Option::None,
                        }
                    });

                    quote!((<#part as #ms::Part>::PRESENCE + <#part as #ms::Part>::WIDTH))
                } else {
                    out.reads.push(quote_spanned! {ty.span()=>
                        #ident: <#part as #ms::Part>::read(#row, #at + #offset)?
                    });
                    out.presence.push(quote!(<#part as #ms::Part>::PRESENCE));

                    quote!(<#part as #ms::Part>::WIDTH)
                }
            }
            FieldKind::Loaded(spec) => {
                self.loaded(field, spec, out)?;

                quote!(0)
            }
        })
    }

    /// What `field`, a column field, needs of a left join it reads from:
    /// `Opt` for an `Option`, `Plain` otherwise.
    pub(in crate::read_model) fn admits(&self, field: &ModelField) -> TokenStream {
        let ms = &self.ms;

        match field.optional() {
            true => quote!(#ms::Opt),
            false => quote!(#ms::Plain),
        }
    }

    /// The table, column and source of a `Base` or `From` kind; `admits`
    /// (`Plain` or `Opt`) is what reading it needs of a left join.
    fn column_of<'k>(
        &self,
        kind: &'k FieldKind,
        admits: &TokenStream,
    ) -> (TokenStream, &'k syn::Ident, TokenStream) {
        let ms = &self.ms;

        match kind {
            FieldKind::From {
                table,
                column,
                source,
            } => {
                let base = Locals::new().base;
                let found = self.source_of(table, source.as_ref(), admits);
                let source = quote_spanned! {table.span()=>
                    #ms::SourceId(#base.0 + const { #found })
                };

                (quote!(#table), column, source)
            }
            FieldKind::Base { column } => {
                let (table, base) = (&self.base, Locals::new().base);

                (quote!(#table), column, quote!(#base))
            }
            FieldKind::Join { .. } | FieldKind::Aggregate { .. } | FieldKind::Loaded(_) => {
                unreachable!("only a column field names a column")
            }
        }
    }

    /// The constant expression of the source that `table` is, found by type
    /// among the base (`0`) and the global joins; `source` pins it, and
    /// `admits` is as for [`column_of`](Self::column_of).
    pub(in crate::read_model) fn source_of(
        &self,
        table: &syn::Path,
        source: Option<&syn::LitInt>,
        admits: &TokenStream,
    ) -> TokenStream {
        let ms = &self.ms;
        let rows = self.rows(self.joins.len());
        let pin = match source {
            Some(n) => quote_spanned!(n.span()=> #ms::At<#n>),
            None => quote!(_),
        };

        quote_spanned!(table.span()=> #ms::from_source::<#rows, #table, #pin, _, #admits>())
    }

    /// The handle of `column` of `table`, for a field of type `ty` to be read
    /// from or written to: the column constant when `ty` mentions a type
    /// parameter, since the field's bound is on that constant's type.
    pub(in crate::read_model) fn typed_handle(
        &self,
        table: &TokenStream,
        column: &syn::Ident,
        ty: &syn::Type,
    ) -> TokenStream {
        match mentions_param(ty, &self.params) {
            true => column_path(table, column),
            false => self.handle(table, column),
        }
    }

    /// The handle of `column` of `table`, a misspelled one reported at it.
    pub(in crate::read_model) fn handle(
        &self,
        table: &TokenStream,
        column: &syn::Ident,
    ) -> TokenStream {
        let ms = &self.ms;

        quote_spanned!(column.span()=> <#table as #ms::Handles>::FIELDS.#column)
    }

    /// A column field: `column` of `table`, source `source`.
    fn column(
        &self,
        field: &ModelField,
        table: &TokenStream,
        column: &syn::Ident,
        source: &TokenStream,
        offset: &TokenStream,
        out: &mut Emitted,
    ) {
        let ms = &self.ms;
        let ModelField {
            vis,
            ident,
            ty,
            group,
            ..
        } = field;
        let handle = self.handle(table, column);
        let read = self.typed_handle(table, column, ty);
        let Locals { plan, row, at, .. } = Locals::new();

        if *group {
            out.plans.push(quote! {
                #plan.group(#source, #handle.column_ref());
            });
        }

        out.members.push(quote_spanned! {ident.span()=>
            #vis #ident: #ms::ModelColumn<#ty>
        });
        out.inits.push(quote_spanned! {ident.span()=>
            #ident: #ms::ModelColumn::new(#source, #handle.column_ref())
        });
        out.plans.push(quote! {
            #plan.column(#source, #handle.column_ref());
        });
        out.reads.push(quote_spanned! {ty.span()=>
            #ident: #ms::ReadAs::<#ty>::read_as(&#read, #row, #at + #offset)?
        });
    }
}
