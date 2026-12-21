//! `#[derive(Filter)]`: a struct of criteria as a reusable filter. A plain
//! field is required and always adds its condition; an `Option` field adds
//! it only when set.
//!
//! ```text
//! #[derive(Filter)]
//! #[filter(entity = Book)]
//! struct BookFilter {
//!     #[filter(eq = Book::author_id)] author: Option<i64>,
//!     #[filter(is_in = status, empty = match_none)] statuses: Option<Vec<Status>>,
//!     #[filter(eq = Author::name)] author_name: Option<String>,   // a joined entity
//!     #[filter(with = by_year)] year: Option<i32>,
//!     #[filter(flatten)] dates: DateRange,
//! }
//! ```
//!
//! Every field names its operator; nothing is inferred from names. A field
//! whose column belongs to another entity makes the filter a join filter:
//! it then implements only `JoinFilter`, not `Filter`.
//!
//! A filter may have type and const parameters. A compared field whose
//! type mentions one is bounded to compare with its column's entity field
//! (a value of the field's base type, or a pattern for `like`), named
//! through the entity's `FieldColumn` projection, and compares as a clone
//! of its value: `&str`, `String` and `i64` all fit a parameter that way,
//! where a reference to it would not. `with` and `flatten` fields carry the
//! bounds the struct declares.

#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{
    Data, DeriveInput, Fields, GenericParam, Ident, Path, Type, TypeParam, WherePredicate,
    parse_quote,
};

use crate::column::{bound_at, field_column};
use crate::model::{column_path, mentions_param, support_path, type_params};
use crate::query::{path_key, single_generic};

/// An operator that compares a column with the field's value.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Op {
    Eq,
    Ne,
    Lt,
    Lte,
    Gt,
    Gte,
    Like,
    Ilike,
    IsIn,
    IsNull,
}

impl Op {
    fn from_key(key: &str) -> Option<Self> {
        Some(match key {
            "eq" => Op::Eq,
            "ne" => Op::Ne,
            "lt" => Op::Lt,
            "lte" => Op::Lte,
            "gt" => Op::Gt,
            "gte" => Op::Gte,
            "like" => Op::Like,
            "ilike" => Op::Ilike,
            "is_in" => Op::IsIn,
            "is_null" => Op::IsNull,
            _ => return None,
        })
    }
}

/// What a field does when it is set.
pub(crate) enum Spec {
    /// `op = Entity::field` (or `op = field`, a field of the filter's entity).
    Column {
        op: Op,
        /// The entity, as written, or the filter's.
        entity: TokenStream,
        field: Ident,
        /// An empty `is_in` list matches no row: `empty = match_none`, or by
        /// default on a required field.
        match_none: bool,
    },
    /// `with = path::to::fn`: the function builds the condition.
    With(Path),
    /// `flatten`: a nested filter.
    Flatten,
}

/// One field of the filter, borrowed from the derive input.
pub(crate) struct FilterField<'input> {
    pub(crate) ident: &'input Ident,
    pub(crate) ty: &'input Type,
    pub(crate) spec: Spec,
}

const OPERATORS: &str = "`eq`, `ne`, `lt`, `lte`, `gt`, `gte`, `like`, `ilike`, `is_in`, `is_null`, `with` or `flatten`";

/// `#[filter(entity = Path)]` on the struct.
fn entity_of(input: &DeriveInput) -> syn::Result<Path> {
    let mut entity = None;

    for attr in input.attrs.iter().filter(|a| a.path().is_ident("filter")) {
        attr.parse_nested_meta(|m| {
            if m.path.is_ident("entity") {
                entity = Some(m.value()?.parse()?);

                Ok(())
            } else {
                Err(m.error("unknown `filter` option; expected `entity = Type`"))
            }
        })?;
    }

    entity.ok_or_else(|| {
        syn::Error::new_spanned(
            &input.ident,
            "name the entity the filter is for: `#[filter(entity = Type)]`",
        )
    })
}

/// The field's `#[filter(..)]`.
pub(crate) fn parse_field<'input>(
    field: &'input syn::Field,
    entity: &Path,
) -> syn::Result<FilterField<'input>> {
    let ident = field.ident.as_ref().expect("named field");
    let mut spec: Option<Spec> = None;
    let mut empty: Option<(bool, Span)> = None;
    let mut seen = false;

    for attr in field.attrs.iter().filter(|a| a.path().is_ident("filter")) {
        seen = true;
        attr.parse_nested_meta(|m| {
            let key = m.path.get_ident().map(Ident::to_string).unwrap_or_default();
            let next = if key == "empty" {
                let value: Ident = m.value()?.parse()?;
                let match_none = if value == "absent" {
                    false
                } else if value == "match_none" {
                    true
                } else {
                    return Err(syn::Error::new(
                        value.span(),
                        "expected `absent` or `match_none`",
                    ));
                };

                empty = Some((match_none, m.path.span()));

                return Ok(());
            } else if key == "flatten" {
                Spec::Flatten
            } else if key == "with" {
                Spec::With(m.value()?.parse()?)
            } else if let Some(op) = Op::from_key(&key) {
                let mut path: Path = m.value()?.call(Path::parse_mod_style)?;
                let field = path.segments.pop().expect("a path").into_value().ident;

                path.segments.pop_punct();

                let entity = if path.segments.is_empty() {
                    quote!(#entity)
                } else {
                    quote!(#path)
                };

                Spec::Column {
                    op,
                    entity,
                    field,
                    match_none: false,
                }
            } else {
                return Err(m.error(format!("unknown `filter` operator; expected {OPERATORS}")));
            };

            if spec.is_some() {
                return Err(m.error("a filter field has one operator"));
            }

            spec = Some(next);

            Ok(())
        })?;
    }

    let Some(mut spec) = spec else {
        let message = if seen {
            format!("name the field's operator: {OPERATORS}")
        } else {
            format!(
                "every field of a filter names its operator: `#[filter(eq = Entity::field)]`, or {OPERATORS}"
            )
        };

        return Err(syn::Error::new(ident.span(), message));
    };

    let required = single_generic(&field.ty, "Option").is_none();

    if let (
        None,
        Spec::Column {
            op: Op::IsIn,
            match_none,
            ..
        },
    ) = (empty, &mut spec)
    {
        *match_none = required;
    }

    if let Some((match_none, span)) = empty {
        match &mut spec {
            Spec::Column {
                op: Op::IsIn,
                match_none: m,
                ..
            } => *m = match_none,
            _ => return Err(syn::Error::new(span, "`empty` applies to `is_in`")),
        }
    }

    Ok(FilterField {
        ident,
        ty: &field.ty,
        spec,
    })
}

/// How the generated code reads columns: plainly (a filter over one
/// entity), or through a join's sources.
enum Mode<'a> {
    Plain {
        entity: &'a Path,
    },
    Join {
        sources: &'a Ident,
        first: TokenStream,
    },
}

/// The condition one set field adds, given its value `value`; an `is_in`
/// list whose items are `cloned` compares clones of them.
fn condition(
    ms: &TokenStream,
    field: &FilterField<'_>,
    op: Op,
    column: &TokenStream,
    value: &Ident,
    cloned: bool,
) -> TokenStream {
    let span = field.ty.span();
    let method = match op {
        Op::Eq => quote!(eq),
        Op::Ne => quote!(ne),
        Op::Lt => quote!(lt),
        Op::Lte => quote!(le),
        Op::Gt => quote!(gt),
        Op::Gte => quote!(ge),
        Op::Like => quote!(like),
        Op::Ilike => return quote_spanned!(span=> #ms::ilike(#column, #value)),
        Op::IsNull => {
            return quote_spanned!(span=> {
                #[allow(unused_imports)]
                use #ms::ExprOps as _;

                if *#value {
                    #column.is_null()
                } else {
                    #column.is_not_null()
                }
            });
        }
        Op::IsIn if cloned => {
            return quote_spanned! {span=>
                #ms::in_items(
                    #column,
                    ::core::iter::Iterator::cloned(::core::iter::IntoIterator::into_iter(#value)),
                )
            };
        }
        Op::IsIn => return quote_spanned!(span=> #ms::in_items(#column, #value)),
    };

    quote_spanned!(span=> #ms::ExprOps::#method(#column, #value))
}

/// Rebinds `value`, a reference to a field of type `ty`, to the value the
/// field lends when `ty` borrows it: `&'a str` compares as `&str`, and
/// `Cow<'a, str>` as `&str` too. Other types compare as they are.
fn borrowed(ty: &Type, value: &Ident) -> TokenStream {
    match ty {
        Type::Reference(_) => quote!(let #value = *#value;),
        _ if is_generic_path(ty, "Cow") => {
            quote!(let #value = ::core::ops::Deref::deref(#value);)
        }
        _ => TokenStream::new(),
    }
}

/// The type a field of type `ty` compares as, after [`borrowed`]: what
/// `&'a T` and `Cow<'a, T>` lend, `T`; other types themselves.
fn lent(ty: &Type) -> &Type {
    match ty {
        Type::Reference(r) => &r.elem,
        _ if is_generic_path(ty, "Cow") => single_generic(ty, "Cow").unwrap_or(ty),
        _ => ty,
    }
}

/// The item type of an `is_in` list of type `ty`, as lent: `T` of
/// `Vec<T>`, `[T]` or `[T; N]`.
fn list_item(ty: &Type) -> Option<&Type> {
    match ty {
        Type::Slice(s) => Some(&s.elem),
        Type::Array(a) => Some(&a.elem),
        _ => single_generic(ty, "Vec"),
    }
}

/// The bound a compared field whose type mentions one of `params` needs:
/// its value compares with the entity field it reads, or is a pattern.
/// `None` for a field without parameters, an `is_null` field, or an
/// `is_in` list of a type other than `Vec`, slice or array.
fn compared_bound(
    ms: &TokenStream,
    field: &FilterField<'_>,
    params: &[Ident],
) -> Option<WherePredicate> {
    let Spec::Column {
        op,
        entity,
        field: column,
        ..
    } = &field.spec
    else {
        return None;
    };
    let value = lent(single_generic(field.ty, "Option").unwrap_or(field.ty));

    if !mentions_param(value, params) {
        return None;
    }

    let projection = field_column(ms, entity, column);
    let base = quote!(<#projection::Value as #ms::ScalarColumn>::Base);
    let compared = |ty: &Type| {
        bound_at(
            ty.span(),
            quote!(#ty: ::core::clone::Clone + #ms::IntoOperand<#base, Scope = #ms::Free>),
        )
    };

    match op {
        Op::IsNull => None,
        Op::Like | Op::Ilike => Some(bound_at(
            value.span(),
            quote!(#value: ::core::clone::Clone + #ms::IntoExpr<::std::string::String, Scope = #ms::Free>),
        )),
        Op::IsIn => list_item(value).map(compared),
        _ => Some(compared(value)),
    }
}

/// Whether `ty` is a path type whose last segment is `name`, with generics.
fn is_generic_path(ty: &Type, name: &str) -> bool {
    let Type::Path(path) = ty else {
        return false;
    };

    path.path
        .segments
        .last()
        .is_some_and(|s| s.ident == name && !s.arguments.is_empty())
}

/// The statements adding one field's condition to `conditions`. A
/// `cloned` field (one bounded by [`compared_bound`]) compares a clone of
/// its value.
fn add_field(
    ms: &TokenStream,
    field: &FilterField<'_>,
    mode: &Mode<'_>,
    conditions: &Ident,
    flatten_index: Option<&Ident>,
    cloned: bool,
) -> TokenStream {
    let value = Ident::new(
        "__rupa_value",
        Span::mixed_site().located_at(field.ty.span()),
    );
    let name = &field.ident;
    let check = |cond: TokenStream| match mode {
        Mode::Plain { entity } => quote!(#ms::within::<#entity, _>(#cond)),
        Mode::Join { first, .. } => quote!(#ms::within_join::<#first, _>(#cond)),
    };
    let optional = single_generic(field.ty, "Option").is_some();
    let add = match &field.spec {
        Spec::Column {
            op,
            entity,
            field: column,
            match_none,
        } => {
            let handle = column_path(entity, column);
            let handle = match mode {
                Mode::Plain { .. } => handle,
                Mode::Join { sources, .. } => quote!(#ms::source_col(#sources, #handle)),
            };
            let checked = check(condition(ms, field, *op, &handle, &value, cloned));
            let inner = single_generic(field.ty, "Option").unwrap_or(field.ty);
            let mut lent = borrowed(inner, &value);

            if cloned && *op != Op::IsIn {
                lent.extend(quote!(let #value = ::core::clone::Clone::clone(#value);));
            }

            if *op == Op::IsIn && !*match_none {
                quote! {
                    #lent
                    if ::core::iter::Iterator::next(&mut ::core::iter::IntoIterator::into_iter(#value)).is_some() {
                        #conditions.and(#checked);
                    }
                }
            } else {
                quote!(#lent #conditions.and(#checked);)
            }
        }
        Spec::With(path) => {
            let checked = check(quote_spanned!(path.span()=> #path(#value)));

            quote!(#conditions.and(#checked);)
        }
        Spec::Flatten => {
            let cond = match (mode, flatten_index) {
                (Mode::Join { sources, .. }, Some(index)) => {
                    quote_spanned!(field.ty.span()=> #ms::JoinFilter::<_, #index>::condition_over(#value, #sources))
                }
                _ => quote_spanned!(field.ty.span()=> #ms::Filter::condition(#value)),
            };
            let checked = check(cond);

            quote!(#conditions.and(#checked);)
        }
    };

    if optional {
        quote! {
            if let ::core::option::Option::Some(#value) = &self.#name {
                #add
            }
        }
    } else {
        quote! {
            {
                let #value = &self.#name;
                #add
            }
        }
    }
}

pub fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    let ms = support_path(&input)?;

    let entity = entity_of(&input)?;
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "Filter can only be derived for structs",
        ));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "Filter requires a struct with named fields",
        ));
    };
    let fields = named
        .named
        .iter()
        .map(|f| parse_field(f, &entity))
        .collect::<syn::Result<Vec<_>>>()?;
    let ident = &input.ident;
    let params = type_params(&input.generics);
    let mut generics = input.generics.clone();
    let bounds: Vec<_> = fields
        .iter()
        .map(|f| compared_bound(&ms, f, &params))
        .collect();
    let cloned: Vec<bool> = bounds.iter().map(Option::is_some).collect();

    generics
        .make_where_clause()
        .predicates
        .extend(bounds.into_iter().flatten());

    let (impl_generics, ty_generics, where_clause) = generics.split_for_impl();
    let own = path_key(&quote!(#entity));
    let mut entities = BTreeMap::new();

    for field in &fields {
        if let Spec::Column { entity, .. } = &field.spec {
            entities.entry(path_key(entity)).or_insert(entity);
        }
    }

    let joined = entities.keys().any(|key| *key != own);
    let conditions = Ident::new("__rupa_conditions", Span::mixed_site());
    let sources = Ident::new("__rupa_sources", Span::mixed_site());
    let plain = (!joined).then(|| {
        let mode = Mode::Plain { entity: &entity };
        let adds = fields
            .iter()
            .zip(&cloned)
            .map(|(f, cloned)| add_field(&ms, f, &mode, &conditions, None, *cloned));

        quote! {
            #[automatically_derived]
            impl #impl_generics #ms::Filter for #ident #ty_generics #where_clause {
                type Scope = #entity;

                fn condition(&self) -> #ms::Expr<bool, #entity> {
                    let mut #conditions = #ms::Conditions::new();
                    #(#adds)*
                    #conditions.finish()
                }
            }

            #[automatically_derived]
            impl #impl_generics #ms::IntoExpr<bool> for #ident #ty_generics #where_clause {
                type Scope = #entity;

                fn into_node(self) -> #ms::ExprNode {
                    #ms::Filter::condition(&self).into_node()
                }
            }
        }
    });
    let source_type = Ident::new("__RupaSources", Span::mixed_site());
    let first = quote!(#entity);
    let sources_bound = if fields.iter().any(|f| matches!(f.spec, Spec::With(_))) {
        quote!(#ms::Sources<First = #entity>)
    } else {
        quote!(#ms::Sources)
    };
    let mode = Mode::Join {
        sources: &sources,
        first,
    };
    let entity_params: Vec<Ident> = (0..entities.len())
        .map(|n| format_ident!("__RupaAt{n}"))
        .collect();
    let entity_types = entities.values();
    let mut flatten_params: Vec<Ident> = Vec::new();
    let mut flatten_bounds: Vec<WherePredicate> = Vec::new();
    let adds: Vec<TokenStream> = fields
        .iter()
        .zip(&cloned)
        .map(|(f, cloned)| {
            if !matches!(f.spec, Spec::Flatten) {
                return add_field(&ms, f, &mode, &conditions, None, *cloned);
            }

            let param = format_ident!("__RupaNested{}", flatten_params.len());
            let inner = single_generic(f.ty, "Option").unwrap_or(f.ty);

            flatten_bounds.push(parse_quote!(#inner: #ms::JoinFilter<#source_type, #param>));

            let add = add_field(&ms, f, &mode, &conditions, Some(&param), false);

            flatten_params.push(param);

            add
        })
        .collect();

    let mut join_generics = generics.clone();
    let added = [&source_type]
        .into_iter()
        .chain(&entity_params)
        .chain(&flatten_params)
        .map(|param| GenericParam::Type(TypeParam::from(param.clone())));

    join_generics.params.extend(added);
    join_generics.make_where_clause().predicates.extend(
        [parse_quote!(#source_type: #sources_bound #(+ #ms::Has<#entity_types, #entity_params>)*)]
            .into_iter()
            .chain(flatten_bounds),
    );

    let join_impl_generics = join_generics.split_for_impl().0;
    let join_where = &join_generics.where_clause;

    Ok(quote! {
        #plain

        #[automatically_derived]
        impl #join_impl_generics
            #ms::JoinFilter<#source_type, (#(#entity_params,)* #(#flatten_params,)*)> for #ident #ty_generics
        #join_where
        {
            fn condition_over(&self, #sources: &#source_type) -> #ms::Expr<bool, #ms::InJoin> {
                let _ = #sources;
                let mut #conditions = #ms::Conditions::new();
                #(#adds)*
                #conditions.finish()
            }
        }
    })
}
