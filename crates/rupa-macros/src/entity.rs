//! `#[derive(Entity)]`: the `Relation`, `Entity` and `FromRow` impls, plus one typed
//! column handle constant per field (`User::EMAIL`), through which `#[query]`,
//! `on!`, `Model` and the write-shape derives resolve columns.
//!
//! It grants no read-by-id or write surface unless `#[entity(..)]` names a
//! capability (`get`, `insert`, `update_columns`, `delete`).

use std::collections::BTreeSet;

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::spanned::Spanned;
use syn::{DeriveInput, Ident, LitStr};

use crate::capability::{self, EntityCapabilities};
use crate::column;
use crate::foreign_key::ForeignKeyDecl;
use crate::model::{self, const_ident};

pub fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    concrete(&input)?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Entity")?;
    let ident = &input.ident;
    let vis = &input.vis;
    let (table, schema, unique_keys, foreign_keys, capabilities) = table(&input)?;

    let ids: Vec<_> = fields.iter().filter(|f| f.id).collect();
    let id = Id::of(ident, &ids)?;

    column::check_handles(ident, &fields, "#[derive(Entity)]")?;

    let consts = fields.iter().map(|f| column::handle(&ms, ident, vis, f));
    let handles = column::handles(&ms, ident, vis, &fields);
    let metas = fields.iter().map(|f| column::meta(&ms, f));
    let reads = fields.iter().enumerate().map(|(i, f)| {
        let (fi, handle) = (&f.ident, const_ident(&f.ident));
        quote!(#fi: Self::#handle.read(row, #i)?)
    });
    let encodes = fields.iter().map(|f| {
        let (fi, handle) = (&f.ident, const_ident(&f.ident));
        quote!(Self::#handle.encode(&self.#fi))
    });

    let required = column::insert_required(ident, vis, &fields);
    let id_columns = ids.iter().map(|f| &f.column);
    let Id {
        ty: id_ty,
        by_ref: id_ref,
        by_ref_anon: id_ref_anon,
        value: id_value,
    } = id;
    let unique_keys = unique_keys
        .map(|keys| keys.tokens(&ms, &fields))
        .transpose()?;

    let relations = fields
        .iter()
        .filter_map(|f| {
            f.references
                .as_ref()
                .map(|target| relation(&ms, &input, f, target))
        })
        .collect::<syn::Result<Vec<_>>>()?;
    let key_relations = foreign_keys
        .iter()
        .map(|key| key.expand(&ms, &input, &fields))
        .collect::<syn::Result<Vec<_>>>()?;
    let key_references = (!key_relations.is_empty()).then(|| {
        let references = key_relations.iter().map(|key| &key.reference);

        quote! {
            const KEY_REFERENCES: &'static [#ms::KeyReference] = &[#(#references),*];
        }
    });
    let key_items = key_relations.iter().map(|key| &key.items);
    let capabilities = capabilities.impls(&ms, ident, &fields);

    Ok(quote! {
        #(#relations)*

        #(#key_items)*

        impl #ident {
            #(#consts)*

            #required
        }

        #handles

        impl #ms::FromRow for #ident {
            fn from_row(row: &dyn #ms::Row) -> #ms::Result<Self, #ms::ResultError> {
                #ms::Result::Ok(Self { #(#reads,)* })
            }
        }

        impl #ms::Relation for #ident {
            const TABLE: #ms::TableRef = #ms::TableRef {
                schema: #schema,
                name: #table,
                primary_key: &<Self as #ms::Relation>::ID_COLUMNS,
            };
            const ID_COLUMNS: &'static [&'static str] = &[#(#id_columns),*];
            const COLUMNS: &'static [#ms::ColumnMeta] = &[#(#metas),*];
            #unique_keys
            #key_references
        }

        impl #ms::Entity for #ident {
            type Id = #id_ty;
            type IdRef<'a> = #id_ref;

            fn id(&self) -> #id_ref_anon {
                #id_value
            }

            fn to_values(&self) -> #ms::Vec<#ms::Value> {
                ::std::vec![#(#encodes),*]
            }
        }

        #capabilities
    })
}

/// The id of an entity, from its `#[id]` fields: the field's type and a
/// borrow of it for one field, tuples of them in field order for several.
struct Id {
    ty: TokenStream,
    by_ref: TokenStream,
    by_ref_anon: TokenStream,
    value: TokenStream,
}

impl Id {
    /// The most id columns a composite id has: the arities `IdValues` and
    /// `IdArg` are implemented for.
    const MAX_PARTS: usize = 4;

    fn of(ident: &Ident, ids: &[&model::Field]) -> syn::Result<Self> {
        match ids {
            [] => Err(syn::Error::new_spanned(
                ident,
                "an entity needs at least one `#[id]` field",
            )),
            [id] => {
                let (fi, ty) = (&id.ident, &id.ty);

                Ok(Self {
                    ty: quote!(#ty),
                    by_ref: quote!(&'a #ty),
                    by_ref_anon: quote!(&#ty),
                    value: quote!(&self.#fi),
                })
            }
            parts => {
                if let Some(extra) = parts.get(Self::MAX_PARTS) {
                    return Err(syn::Error::new(
                        extra.ident.span(),
                        format!(
                            "a composite id has at most {} `#[id]` fields",
                            Self::MAX_PARTS
                        ),
                    ));
                }

                if let Some(generated) = parts.iter().find(|f| f.identity) {
                    return Err(syn::Error::new(
                        generated.ident.span(),
                        "`#[id(generated)]` needs a single `#[id]` field: an identity is never part of a composite key",
                    ));
                }

                let (idents, tys): (Vec<_>, Vec<_>) =
                    parts.iter().map(|f| (&f.ident, &f.ty)).unzip();

                Ok(Self {
                    ty: quote!((#(#tys,)*)),
                    by_ref: quote!((#(&'a #tys,)*)),
                    by_ref_anon: quote!((#(&#tys,)*)),
                    value: quote!((#(&self.#idents,)*)),
                })
            }
        }
    }
}

/// The parts of `#[entity(..)]`: the table name, the schema expression
/// (`Option<&str>`), the declared unique keys, the composite foreign keys and
/// the entity capabilities.
type TableAttr = (
    LitStr,
    TokenStream,
    Option<UniqueKeys>,
    Vec<ForeignKeyDecl>,
    EntityCapabilities,
);

/// Refuses an entity with generic parameters or a where clause: a table
/// has one set of column types, which schema generation and migrations
/// snapshot, so an entity is concrete.
fn concrete(input: &DeriveInput) -> syn::Result<()> {
    if input.generics.params.is_empty() && input.generics.where_clause.is_none() {
        return Ok(());
    }

    let ident = &input.ident;

    Err(syn::Error::new_spanned(
        &input.generics,
        format!(
            "an Entity can't have generic parameters: schema generation and migrations snapshot \
             each table with concrete column types. Give `{ident}` concrete field types, through a \
             type alias (`type Payload = Doc<Settings>;`) or a concrete wrapper struct per table; \
             write shapes, filters and models over it may be generic"
        ),
    ))
}

/// `#[entity(table = "..", schema = "..", unique_keys(..), foreign_key(..),
/// get, insert, update_columns, delete)]`.
fn table(input: &DeriveInput) -> syn::Result<TableAttr> {
    let ms = model::support_path(input)?;
    let (mut table, mut schema): (Option<LitStr>, Option<LitStr>) = (None, None);
    let mut unique_keys: Option<UniqueKeys> = None;
    let mut foreign_keys = Vec::new();
    let mut capabilities = EntityCapabilities::default();

    for attr in &input.attrs {
        if attr.path().is_ident("entity") {
            attr.parse_nested_meta(|m| {
                if m.path.is_ident("table") {
                    table = Some(m.value()?.parse()?);
                } else if m.path.is_ident("schema") {
                    schema = Some(m.value()?.parse()?);
                } else if m.path.is_ident("unique_keys") {
                    if unique_keys.is_some() {
                        return Err(m.error("`unique_keys(..)` is declared twice"));
                    }

                    let content;
                    syn::parenthesized!(content in m.input);
                    unique_keys = Some(UniqueKeys(
                        content.parse_terminated(UniqueKeyDecl::parse, syn::Token![,])?,
                    ));
                } else if m.path.is_ident("foreign_key") {
                    foreign_keys.push(ForeignKeyDecl::parse(&m)?);
                } else if !capabilities.parse(&m)? {
                    return Err(m.error(format!(
                        "unknown `entity` option; expected `table = \"..\"`, `schema = \"..\"`, \
                         `unique_keys(..)`, `foreign_key(..)` or a capability: {}",
                        capability::OPTIONS
                    )));
                }

                Ok(())
            })?;
        }
    }

    let table = table.ok_or_else(|| {
        syn::Error::new_spanned(
            &input.ident,
            "missing `#[entity(table = \"...\")]`: the table name is never inferred",
        )
    })?;
    let schema = match schema {
        Some(s) => quote!(#ms::Option::Some(#s)),
        None => quote!(#ms::Option::None),
    };

    Ok((table, schema, unique_keys, foreign_keys, capabilities))
}

/// `unique_keys(field, (a, b), "name" = (a, b))`: every unique key besides
/// the primary key, by field. Declaring the list promises it is complete,
/// which is what lets MySQL upsert on one of them.
struct UniqueKeys(Punctuated<UniqueKeyDecl, syn::Token![,]>);

/// One declared unique key: an optional constraint name and its fields.
struct UniqueKeyDecl {
    name: Option<LitStr>,
    fields: Vec<Ident>,
}

impl UniqueKeyDecl {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.peek(Ident) && input.peek2(syn::Token![=]) {
            let name: Ident = input.parse()?;
            return Err(syn::Error::new(
                name.span(),
                "a unique key is `field`, `(a, b)` or `\"name\" = (a, b)`; a constraint name is a string",
            ));
        }

        let name = if input.peek(LitStr) {
            let name = input.parse()?;
            input.parse::<syn::Token![=]>()?;

            Some(name)
        } else {
            None
        };
        let fields = if input.peek(syn::token::Paren) {
            let content;
            let paren = syn::parenthesized!(content in input);
            let fields = Punctuated::<Ident, syn::Token![,]>::parse_terminated(&content)?;
            if fields.is_empty() {
                return Err(syn::Error::new(
                    paren.span.join(),
                    "a unique key needs at least one field",
                ));
            }

            fields.into_iter().collect()
        } else {
            vec![input.parse()?]
        };

        Ok(Self { name, fields })
    }
}

impl UniqueKeys {
    /// Refuses a key that repeats a field, the primary key, or another key
    /// (as a set of fields), and a constraint name used twice. Each error is
    /// on the offending identifier.
    fn validate(&self, fields: &[model::Field]) -> syn::Result<()> {
        let primary: BTreeSet<String> = fields
            .iter()
            .filter(|f| f.id)
            .map(|f| f.ident.to_string())
            .collect();
        let mut keys = BTreeSet::new();
        let mut names = BTreeSet::new();

        for key in &self.0 {
            let mut set = BTreeSet::new();
            for field in &key.fields {
                if !set.insert(field.to_string()) {
                    return Err(syn::Error::new(
                        field.span(),
                        format!("`{field}` is in this unique key twice"),
                    ));
                }
            }

            let first = key.name.as_ref().map_or(key.fields[0].span(), LitStr::span);
            if set == primary {
                return Err(syn::Error::new(
                    first,
                    "this unique key is the primary key, which is always unique; leave it out",
                ));
            }

            if !keys.insert(set) {
                return Err(syn::Error::new(first, "this unique key is declared twice"));
            }

            if let Some(name) = &key.name
                && !names.insert(name.value())
            {
                return Err(syn::Error::new(
                    name.span(),
                    format!("the constraint name `{}` is used twice", name.value()),
                ));
            }
        }

        Ok(())
    }

    /// `const UNIQUE_KEYS`, with each field resolved to its column.
    fn tokens(&self, ms: &TokenStream, fields: &[model::Field]) -> syn::Result<TokenStream> {
        let keys = self
            .0
            .iter()
            .map(|key| {
                let columns = key
                    .fields
                    .iter()
                    .map(|ident| {
                        let field = fields.iter().find(|f| f.ident == *ident).ok_or_else(|| {
                            syn::Error::new(
                                ident.span(),
                                format!("`unique_keys` names `{ident}`, which is not a field"),
                            )
                        })?;

                        Ok(&field.column)
                    })
                    .collect::<syn::Result<Vec<_>>>()?;
                let name = match &key.name {
                    Some(name) => quote!(#ms::Option::Some(#name)),
                    None => quote!(#ms::Option::None),
                };

                Ok(quote!(#ms::UniqueKey { name: #name, columns: &[#(#columns),*] }))
            })
            .collect::<syn::Result<Vec<_>>>()?;
        self.validate(fields)?;

        Ok(quote! {
            const UNIQUE_KEYS: #ms::Option<&'static [#ms::UniqueKey]> =
                #ms::Option::Some(&[#(#keys),*]);
        })
    }
}

/// A `#[column(references = Target)]` field: a type check, a marker type, the
/// two `JoinTo` impls (this entity joined onto `Target`, and the reverse), and
/// the relation accessor (`relation = name`, or the field name without `_id`).
fn relation(
    ms: &TokenStream,
    input: &DeriveInput,
    f: &model::Field,
    target: &syn::Path,
) -> syn::Result<TokenStream> {
    let (ty, column, ident) = (&f.ty, &f.column, &input.ident);
    let name = match &f.relation {
        Some(name) => name.clone(),
        None => {
            let base = f
                .name
                .strip_suffix("_id")
                .filter(|b| !b.is_empty())
                .unwrap_or(&f.name);
            // `type_id` would make `fn type()`: keywords can't be accessor names.
            syn::parse_str::<Ident>(base).map_err(|_| {
                syn::Error::new(
                    f.ident.span(),
                    format!(
                        "the relation accessor would be named `{base}`, a keyword; \
                         name it: `#[column(references = .., relation = name)]`"
                    ),
                )
            })?;
            Ident::new(base, f.ident.span())
        }
    };
    let span = target.span();

    Ok(relation_items(
        ms,
        input,
        &Relation {
            name: &name,
            through: &f.name,
            target,
            columns: vec![column],
            check: quote_spanned! {span=>
                fn check<F: #ms::RefersTo<<#target as #ms::Referenced>::Id>>() {}
                let _ = check::<#ty>;
            },
            forward: quote_spanned! {span=>
                #ms::relation_on(
                    #ms::ColumnRef::of(new, #column),
                    <#ident as #ms::Relation>::COLUMNS,
                    earlier,
                    <#target as #ms::Relation>::ID_COLUMNS,
                )
            },
            reverse: quote_spanned! {span=>
                #ms::relation_on(
                    #ms::ColumnRef::of(earlier, #column),
                    <#ident as #ms::Relation>::COLUMNS,
                    new,
                    <#target as #ms::Relation>::ID_COLUMNS,
                )
            },
        },
    ))
}

/// A declared relation of an entity onto `target`: its accessor `name`, the
/// fields it goes `through` (for the docs) and their `columns`, the type
/// check of those fields, and the `ON` conditions joining forward (`new`
/// holds the reference) and in reverse (`earlier` holds it).
pub(crate) struct Relation<'a> {
    pub(crate) name: &'a Ident,
    pub(crate) through: &'a str,
    pub(crate) target: &'a syn::Path,
    pub(crate) columns: Vec<&'a LitStr>,
    pub(crate) check: TokenStream,
    pub(crate) forward: TokenStream,
    pub(crate) reverse: TokenStream,
}

/// The items of a declared relation: the type check, a marker type, the two
/// `JoinTo` impls (this entity joined onto the target, and the reverse), and
/// the relation accessor.
pub(crate) fn relation_items(
    ms: &TokenStream,
    input: &DeriveInput,
    relation: &Relation<'_>,
) -> TokenStream {
    let (ident, vis) = (&input.ident, &input.vis);
    let Relation {
        name,
        through,
        target,
        columns,
        check,
        forward,
        reverse,
    } = relation;
    let marker = format_ident!("__RupaRel{}_{}", ident, name);
    let doc = format!("The relation through `{through}`, for `join::<..>().inner_via(..)`.");
    let span = target.span();
    let count = columns.len();
    let columns = quote!(&[#(#columns),*]);
    let ids = quote!(<#target as #ms::Relation>::ID_COLUMNS);

    quote_spanned! {span=>
        #[doc(hidden)]
        #[allow(non_camel_case_types)]
        #vis struct #marker;

        const _: () = {
            #check
        };

        impl #ms::RelationKey for #marker {
            const EDGE: #ms::RelationEdge = #ms::RelationEdge::new(
                <#ident as #ms::Relation>::TABLE,
                #columns,
                <#target as #ms::Relation>::TABLE,
                #ids,
            );
        }

        impl #ms::JoinTo<#target, #ms::Fwd, #marker> for #ident {
            const LINK: &'static [(&'static str, &'static str)] =
                &#ms::relation_link::<#count>(#columns, #ids);

            fn on(new: #ms::SourceId, earlier: #ms::SourceId) -> #ms::ExprNode {
                #forward
            }
        }

        impl #ms::JoinTo<#ident, #ms::Rev, #marker> for #target {
            const LINK: &'static [(&'static str, &'static str)] =
                &#ms::relation_link::<#count>(#ids, #columns);

            fn on(new: #ms::SourceId, earlier: #ms::SourceId) -> #ms::ExprNode {
                #reverse
            }
        }

        impl #ident {
            #[doc = #doc]
            #[allow(dead_code, reason = "a derived accessor exists for every relation, used or not")]
            #vis const fn #name() -> #ms::Rel<#marker> {
                #ms::Rel::new()
            }
        }
    }
}
