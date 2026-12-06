//! `#[derive(Model)]` output: the handle struct, `Part`, `FromRow` and
//! `Model`.
//!
//! Sources are numbered from the model's base, `0`: the global joins are
//! `1..=g`, then each joined field takes its part's sources, in field
//! order. Every number is relative to the `base` the generated functions
//! receive, so the same code serves a model read on its own and one nested
//! in another.

use std::collections::BTreeSet;

use proc_macro2::{Ident, Literal, Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::Type;
use syn::spanned::Spanned;

use crate::column::{bound_at, field_column};
use crate::model::{column_path, mentions_param, option_inner};
use crate::query::{Ctx, Fields, JoinKind, JoinOn, JoinSpec, ModelScope, order_key, respan};

use super::parse::{FieldKind, Loaded, ModelField, ReadModel};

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

    /// The struct's generics, each type parameter `'static` (as a
    /// [`Part`] is), each column field whose type mentions one bounded to
    /// read its column (`ReadAs`, through the table's `FieldColumn`
    /// projection), and each such joined or `#[loaded]` field bounded to be
    /// a `Part`. The table such a part reads is the struct's to declare
    /// (`where A: Part<Base = Author>`): a generic `#[loaded]` child's
    /// `filter` and `order_by` read that table's columns.
    fn bounded(&self) -> syn::Generics {
        let ms = &self.ms;
        let mut generics = self.generics.clone();
        let mut bounds: Vec<syn::WherePredicate> = self
            .params
            .iter()
            .map(|param| syn::parse_quote!(#param: 'static))
            .collect();

        for field in &self.fields {
            let ty = &field.ty;

            if !mentions_param(ty, &self.params) {
                continue;
            }

            match &field.kind {
                FieldKind::Base { column } => {
                    let base = &self.base;
                    let projection = field_column(ms, &quote!(#base), column);

                    bounds.push(bound_at(
                        ty.span(),
                        quote!(#projection::Column: #ms::ReadAs<#ty>),
                    ));
                }
                FieldKind::From { table, column, .. } => {
                    let projection = field_column(ms, &quote!(#table), column);

                    bounds.push(bound_at(
                        ty.span(),
                        quote!(#projection::Column: #ms::ReadAs<#ty>),
                    ));
                }
                FieldKind::Join { .. } => {
                    let part = part_type(field);

                    bounds.push(bound_at(ty.span(), quote!(#part: #ms::Part)));
                }
                FieldKind::Loaded(spec) => {
                    let child = &spec.child;

                    bounds.push(bound_at(
                        ty.span(),
                        quote!(#child: #ms::Part + ::core::marker::Send),
                    ));
                }
                FieldKind::Aggregate { .. } => {}
            }
        }

        generics.make_where_clause().predicates.extend(bounds);
        generics
    }

    /// The first source of the joined fields: after the base and the
    /// global joins.
    fn first_field_source(&self) -> u16 {
        1 + self.joins.len() as u16
    }

    /// The type of the earlier sources' handles, `Src<_, N>`, up to (not
    /// including) global join `n`, to find a declared relation onto them.
    fn sources_before(&self, n: usize) -> TokenStream {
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
    fn rows(&self, globals: usize) -> TokenStream {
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
    fn tables(&self) -> TokenStream {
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
    fn globals(&self, out: &mut Emitted) -> syn::Result<()> {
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

    /// One field's handle, columns and decoding; returns its width.
    fn field(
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
                let admits = match field.optional() {
                    true => quote!(#ms::Opt),
                    false => quote!(#ms::Plain),
                };
                let (table, column, source) = self.column_of(kind, &admits);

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
            FieldKind::Join { kind, on } => {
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

    /// A `#[loaded]` field: decoded empty, then filled by [`Part::LOADS`]
    /// with the children its relation, filter and order select.
    fn loaded(&self, field: &ModelField, spec: &Loaded, out: &mut Emitted) -> syn::Result<()> {
        let ms = &self.ms;
        let base = &self.base;
        let ident = &field.ident;
        let Loaded {
            span,
            via,
            filter,
            order_by,
            limit,
            child,
            one,
        } = spec;
        let link = match via {
            Some(rel) => quote_spanned! {rel.span()=>
                #ms::link_via::<<#child as #ms::Part>::Base, #base, _>(#rel())
            },
            None => quote_spanned! {*span=>
                #ms::link::<<#child as #ms::Part>::Base, #base, _>()
            },
        };
        let generic = mentions_param(child, &self.params);
        let base_of: Type = syn::parse_quote_spanned!(child.span()=> <#child as #ms::Part>::Base);
        let mut ctx = Ctx {
            ms,
            fields: Fields::Entity(match generic {
                true => &base_of,
                false => child,
            }),
            params: None,
            used: BTreeSet::new(),
            output: None,
            paths: true,
            params_refused: Some(
                "a `#[loaded]` filter takes no parameters: compare the columns with literals",
            ),
            slots: false,
        };
        let mut rows = match generic {
            true => quote_spanned!(child.span()=> #ms::ModelSelect::<#child>::new()),
            false => quote_spanned!(child.span()=> #ms::select::<#child>()),
        };

        if let Some(filter) = filter {
            let cond = ctx.cond(filter)?;

            rows = quote!(#ms::QueryFilter::query_filter(#rows, #cond));
        }

        ctx.output = Some(match generic {
            true => quote!(#base_of),
            false => quote!(#child),
        });
        rows = quote!(<#child as #ms::RowsOf<_>>::rows(#rows));

        for key in order_by {
            let column = order_key(&mut ctx, key)?;
            let dir = match key.desc {
                true => quote!(desc),
                false => quote!(asc),
            };

            rows = quote_spanned! {key.field.span()=>
                #ms::SortRows::sort_rows(#rows, {
                    #[allow(unused_imports)]
                    use #ms::ExprOps as _;
                    #column.#dir()
                })
            };
        }

        let limit = match limit {
            Some(n) => quote_spanned!(n.span()=> #ms::Option::Some(#n)),
            None => quote!(#ms::Option::None),
        };
        let (parent, children) = (
            Ident::new("parent", Span::mixed_site()),
            Ident::new("children", Span::mixed_site()),
        );
        let place = match one {
            true => quote!(#ms::one_child(#children)?),
            false => quote!(#children),
        };

        out.reads.push(quote_spanned! {ident.span()=>
            #ident: ::core::default::Default::default()
        });
        out.loads.push(quote_spanned! {*span=>
            &#ms::Loaded::<Self, #child>::new(
                || #link,
                || -> #ms::Query<#ms::Vec<#child>> { #ms::FinishRows::<#child>::finish(#rows) },
                #limit,
                |#parent: &mut Self, #children: #ms::Vec<#child>| {
                    #parent.#ident = #place;

                    #ms::Result::Ok(())
                },
            )
        });

        Ok(())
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
                let (rows, base) = (self.rows(self.joins.len()), Locals::new().base);
                let pin = match source {
                    Some(n) => quote_spanned!(n.span()=> #ms::At<#n>),
                    None => quote!(_),
                };
                let source = quote_spanned! {table.span()=>
                    #ms::SourceId(#base.0 + const { #ms::from_source::<#rows, #table, #pin, _, #admits>() })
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
        let handle = quote_spanned!(column.span()=> <#table as #ms::Handles>::FIELDS.#column);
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
        let read = match mentions_param(ty, &self.params) {
            true => column_path(table, column),
            false => handle,
        };

        out.reads.push(quote_spanned! {ty.span()=>
            #ident: #ms::ReadAs::<#ty>::read_as(&#read, #row, #at + #offset)?
        });
    }

    /// The condition joining `entity`, source `n`, onto the `earlier`
    /// sources: the one written (`on`), or through the one declared
    /// relation, or the one `via` names. `direction` is `Rev` for a joined
    /// field, which is to-one: the earlier source holds the reference. A
    /// global join takes either (`_`).
    fn on(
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
    fn scope(&self, joining: Joining<'_>) -> ModelScope<'_> {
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

    /// The presence columns: the base's key, then those of each source
    /// joined inner (the global joins, then the joined fields that are not
    /// `Option`), the check that they are all there, and the value of
    /// `Part::PRESENT`, which checks at compile time that each has a
    /// presence column.
    fn presence(&self) -> (TokenStream, TokenStream, TokenStream) {
        let ms = &self.ms;
        let table = &self.base;
        let Locals {
            plan,
            base,
            row,
            at,
            ..
        } = Locals::new();
        let mut plans = vec![quote!(#plan.presence::<#table>(#base);)];
        let mut checks = vec![quote!(#ms::present::<#table>(#row, #at))];
        let mut evaluated = vec![quote!(#ms::presence_check::<#table>();)];
        let mut offset = quote!(1usize);
        let mut start = {
            let first = Literal::u16_unsuffixed(self.first_field_source());

            quote!(#first)
        };

        for (i, join) in self.joins.iter().enumerate() {
            let (entity, n) = (&join.entity, Literal::u16_unsuffixed(i as u16 + 1));

            if join.kind == JoinKind::Inner {
                plans.push(quote!(#plan.presence::<#entity>(#ms::SourceId(#base.0 + #n));));
                checks.push(quote!(#ms::present::<#entity>(#row, #at + #offset)));
                evaluated.push(quote!(#ms::presence_check::<#entity>();));
                offset = quote!(#offset + 1);
            }
        }

        for field in &self.fields {
            let FieldKind::Join { kind, .. } = &field.kind else {
                continue;
            };
            let part = part_type(field);

            if *kind == JoinKind::Inner && !field.optional() {
                let source = quote!(#ms::SourceId(#base.0 + (#start)));

                plans.push(quote!(<#part as #ms::Part>::presence(#plan, #source);));
                checks.push(quote!(<#part as #ms::Part>::present(#row, #at + #offset)));
                evaluated.push(quote!(let () = <#part as #ms::Part>::PRESENT;));
                offset = quote!(#offset + <#part as #ms::Part>::PRESENCE);
            }

            start = quote!(#start + <#part as #ms::Part>::SOURCES);
        }

        let present = match checks.len() {
            1 => checks.swap_remove(0),
            _ => quote!(#ms::Result::Ok(#(#checks?)&&*)),
        };

        (quote!(#(#plans)*), present, quote!({ #(#evaluated)* }))
    }
}

/// The join whose condition is being lowered.
#[derive(Clone, Copy)]
enum Joining<'a> {
    /// The global join at this index, source `index + 1`.
    Global(usize),
    /// The joined field of this name.
    Field(&'a Ident),
}

/// The entity or model a joined field holds: the field's type, or what
/// its `Option` holds.
fn part_type(field: &ModelField) -> TokenStream {
    let ty: &Type = &field.ty;

    match option_inner(ty) {
        Some(inner) => quote!(#inner),
        None => quote!(#ty),
    }
}

fn join_kind(ms: &TokenStream, kind: JoinKind) -> TokenStream {
    match kind {
        JoinKind::Inner => quote!(#ms::JoinKind::Inner),
        JoinKind::Left => quote!(#ms::JoinKind::Left),
    }
}
