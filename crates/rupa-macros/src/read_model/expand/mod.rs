//! `#[derive(Model)]` output: the handle struct, `Part`, `FromRow` and
//! `Model`.
//!
//! Sources are numbered from the model's base, `0`: the global joins are
//! `1..=g`, then each joined field takes its part's sources, in field
//! order. Every number is relative to the `base` the generated functions
//! receive, so the same code serves a model read on its own and one nested
//! in another.

mod bounds;
mod fields;
mod joins;
mod loaded;
mod presence;

use proc_macro2::{Ident, Literal, Span, TokenStream};
use quote::{quote, quote_spanned};

use self::joins::part_type;
use super::parse::{FieldKind, ReadModel};

/// The parameters of the generated functions, and the one local they
/// bind, all `Span::mixed_site()`: a join condition, written by the user
/// and emitted in `Part::plan`, resolves its own names (a DSL function
/// `left`, a table `Plan`) and never these.
struct Locals {
    plan: Ident,
    base: Ident,
    left: Ident,
    row: Ident,
    at: Ident,
}

impl Locals {
    fn new() -> Self {
        let local = |name| Ident::new(name, Span::mixed_site());

        Self {
            plan: local("plan"),
            base: local("base"),
            left: local("left"),
            row: local("row"),
            at: local("at"),
        }
    }
}

/// What one field adds to each generated item.
#[derive(Default)]
struct Emitted {
    members: Vec<TokenStream>,
    inits: Vec<TokenStream>,
    plans: Vec<TokenStream>,
    reads: Vec<TokenStream>,
    sources: Vec<TokenStream>,
    widths: Vec<TokenStream>,
    presence: Vec<TokenStream>,
    checks: Vec<TokenStream>,
    loads: Vec<TokenStream>,
}

impl ReadModel {
    pub(super) fn expand(&self) -> syn::Result<TokenStream> {
        let Self {
            ident,
            handles,
            vis,
            ms,
            base: table,
            ..
        } = self;
        let Locals {
            plan,
            base,
            left,
            row,
            at,
        } = Locals::new();
        let doc = format!(
            "The handles of `{ident}`'s fields, for its select's closures. Generated code's; not public API."
        );
        let mut out = Emitted::default();
        let generics = self.bounded();
        let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
        let generic = !self.params.is_empty();

        self.globals(&mut out)?;

        let first = Literal::u16_unsuffixed(self.first_field_source());
        let mut offset = quote!(0usize);
        let mut start = quote!(#first);

        for field in &self.fields {
            let width = self.field(field, &offset, &start, &mut out)?;

            offset = quote!(#offset + #width);
            out.widths.push(width);

            if let FieldKind::Join { .. } = field.kind {
                let part = part_type(field);

                start = quote!(#start + <#part as #ms::Part>::SOURCES);
            }
        }

        let Emitted {
            members,
            inits,
            plans,
            reads,
            sources,
            widths,
            presence,
            checks,
            loads,
        } = out;
        let globals = Literal::u16_unsuffixed(self.joins.len() as u16);
        let (presence_plan, present, present_const) = self.presence();
        let tables = self.tables();
        let batch_loads = (!loads.is_empty()).then(|| {
            quote! {
                fn batch_loads() -> #ms::Option<#ms::BatchLoads<Self>> {
                    #ms::Option::Some(#ms::BatchLoads::of())
                }
            }
        });
        let loads = (!loads.is_empty()).then(|| {
            quote! {
                const LOADS: &'static [&'static dyn #ms::LoadField<Self>] = &[#(#loads,)*];
            }
        });
        let snapshot = self
            .snapshot
            .as_ref()
            .map(|snapshot| quote_spanned!(snapshot.span()=> const SNAPSHOT: bool = #snapshot;));
        let (checks, checked) = match generic {
            false => (quote!(#(const _: () = #checks;)*), TokenStream::new()),
            true => (TokenStream::new(), quote!(#(const { #checks };)*)),
        };
        let params = &self.params;
        let (members, inits, handle_impls) = match generic {
            false => (
                quote!(#(#members,)*),
                quote!(#(#inits,)*),
                quote!(#[derive(::core::clone::Clone, ::core::marker::Copy, ::core::fmt::Debug)]),
            ),
            true => (
                quote!(#(#members,)* __rupa_types: ::core::marker::PhantomData<fn() -> (#(#params,)*)>,),
                quote!(#(#inits,)* __rupa_types: ::core::marker::PhantomData,),
                TokenStream::new(),
            ),
        };
        let handle_impls_after = generic.then(|| {
            quote! {
                impl #impl_generics ::core::clone::Clone for #handles #ty_generics #where_clause {
                    fn clone(&self) -> Self {
                        *self
                    }
                }

                impl #impl_generics ::core::marker::Copy for #handles #ty_generics #where_clause {}

                impl #impl_generics ::core::fmt::Debug for #handles #ty_generics #where_clause {
                    fn fmt(&self, f: &mut ::core::fmt::Formatter<'_>) -> ::core::fmt::Result {
                        f.debug_struct(::core::stringify!(#handles)).finish_non_exhaustive()
                    }
                }
            }
        });

        Ok(quote! {
            const _: () = {
                #[doc = #doc]
                #[doc(hidden)]
                #[allow(dead_code, reason = "generated for every model, used or not")]
                #handle_impls
                #vis struct #handles #impl_generics #where_clause {
                    #members
                }

                #handle_impls_after

                #checks

                impl #impl_generics #ms::CursorRows for #ident #ty_generics #where_clause {
                    const KEYS: #ms::Option<#ms::SourceKeys> = #ms::Option::None;
                }

                impl #impl_generics #ms::Part for #ident #ty_generics #where_clause {
                    type Base = #table;
                    type Fields = #handles #ty_generics;
                    type Tables = #tables;
                    type Scope = #ms::InJoin;

                    const SOURCES: u16 = 1 + #globals #(+ #sources)*;
                    const WIDTH: usize = 0 #(+ #widths)*;
                    const PRESENCE: usize = 1 #(+ #presence)*;
                    const PRESENT: () = #present_const;
                    #loads
                    #snapshot

                    #[allow(unused_variables, reason = "a model without fields reads no source")]
                    fn fields(#base: #ms::SourceId) -> #handles #ty_generics {
                        #handles { #inits }
                    }

                    #[allow(unused_variables, reason = "a model without joins has no join to make left")]
                    fn plan(#plan: &mut #ms::Plan, #base: #ms::SourceId, #left: bool) {
                        #checked
                        #(#plans)*
                    }

                    fn presence(#plan: &mut #ms::Plan, #base: #ms::SourceId) {
                        #presence_plan
                    }

                    fn present(
                        #row: &dyn #ms::Row,
                        #at: usize,
                    ) -> #ms::Result<bool, #ms::ResultError> {
                        #present
                    }

                    #[allow(unused_variables, reason = "a model without fields reads no column")]
                    fn read(#row: &dyn #ms::Row, #at: usize) -> #ms::Result<Self, #ms::ResultError> {
                        #ms::Result::Ok(Self { #(#reads,)* })
                    }
                }

                impl #impl_generics #ms::FromRow for #ident #ty_generics #where_clause {
                    fn from_row(row: &dyn #ms::Row) -> #ms::Result<Self, #ms::ResultError> {
                        <Self as #ms::Part>::read(row, 0)
                    }

                    #batch_loads
                }

                impl #impl_generics #ms::Model for #ident #ty_generics #where_clause {
                    type Select = #ms::ModelSelect<Self>;

                    fn select() -> #ms::ModelSelect<Self> {
                        #ms::ModelSelect::new()
                    }
                }
            };
        })
    }
}
