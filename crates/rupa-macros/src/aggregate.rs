//! `#[derive(Aggregate)]`: a struct a grouped select decodes into, one per
//! group, with each field a grouping key, a column the grouped primary key
//! of its table determines (`#[from(..)]`), or an aggregate.
//!
//! ```ignore
//! #[derive(Aggregate)]
//! struct BooksPerAuthor {
//!     #[group_by(Author::NAME)] author: String,
//!     #[count(Book::ID)] books: i64,
//!     #[sum(Book::PAGES)] pages: Option<i64>,
//!     #[avg(Book::PAGES)] avg_pages: Option<f64>,
//!     #[count] rows: i64,
//! }
//! ```
//!
//! Generated: `FromRow` (fields read in order, by position);
//! `Aggregated<R, M>`, whose projection is the fields' expressions and
//! whose grouping keys are the `#[group_by]` fields, each column taken
//! from the source of its entity in `R` (`PartOf`), as `#[derive(Joined)]`
//! finds it; and a handle per field (`BooksPerAuthor::BOOKS`) for
//! `having` and `order_by`. A field whose type isn't the expression's
//! fails to compile; a key or column of a left-joined entity must be an
//! `Option`.

use proc_macro2::TokenStream;
use quote::{format_ident, quote, quote_spanned};
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Data, DeriveInput, Fields, Ident, LitInt, Path, Token, Type};

use crate::joined::parse_source;
use crate::model::{self, column_path, const_ident, option_inner};

/// What a field holds.
enum Kind {
    /// `#[group_by(Entity::COLUMN)]`
    Key,
    /// `#[from(Entity::COLUMN)]`: read as is, not grouped by; valid when
    /// its table's primary key is grouped.
    Column,
    /// `#[count]`: `COUNT(*)`.
    Rows,
    /// `#[count(..)]`, `#[sum(..)]`, ..: the function building it.
    Aggregate(Ident),
}

/// A column an attribute names, and the entity it belongs to.
struct Target {
    entity: Path,
    column: Ident,
    /// `source = N`
    at: Option<LitInt>,
}

/// One field of the struct, borrowed from the input.
struct Part<'input> {
    ident: &'input Ident,
    ty: &'input Type,
    kind: Kind,
    target: Option<Target>,
}

const FUNCTIONS: [&str; 8] = [
    "group_by",
    "from",
    "count",
    "count_distinct",
    "sum",
    "avg",
    "min",
    "max",
];

fn target(input: ParseStream) -> syn::Result<Target> {
    let mut entity = input.call(Path::parse_mod_style)?;
    let at = if input.peek(Token![,]) {
        input.parse::<Token![,]>()?;
        Some(parse_source(input)?)
    } else {
        None
    };

    if entity.segments.len() < 2 {
        return Err(syn::Error::new_spanned(
            &entity,
            "name the entity and its column: `Entity::COLUMN`",
        ));
    }

    let column = entity
        .segments
        .pop()
        .expect("two segments")
        .into_value()
        .ident;
    entity.segments.pop_punct();

    Ok(Target { entity, column, at })
}

fn part(field: &syn::Field) -> syn::Result<Part<'_>> {
    let ident = field.ident.as_ref().expect("named field");
    let mut found = None;

    for attr in &field.attrs {
        let Some(name) = FUNCTIONS.iter().find(|f| attr.path().is_ident(f)) else {
            continue;
        };
        let bare = matches!(attr.meta, syn::Meta::Path(_));
        let (kind, target) = match *name {
            "count" if bare => (Kind::Rows, None),
            _ if bare => {
                return Err(syn::Error::new_spanned(
                    attr,
                    format!("name the column: `#[{name}(Entity::COLUMN)]`"),
                ));
            }
            "group_by" => (Kind::Key, Some(attr.parse_args_with(target)?)),
            "from" => (Kind::Column, Some(attr.parse_args_with(target)?)),
            _ => (
                Kind::Aggregate(Ident::new(name, attr.path().span())),
                Some(attr.parse_args_with(target)?),
            ),
        };

        if found.replace((kind, target)).is_some() {
            return Err(syn::Error::new_spanned(
                attr,
                "a field is one grouping key, one column or one aggregate",
            ));
        }
    }

    let (kind, target) = found.ok_or_else(|| {
        syn::Error::new(
            ident.span(),
            "say what this field holds: `#[group_by(Entity::COLUMN)]`, `#[from(Entity::COLUMN)]` (a column its grouped primary key determines), or an aggregate (`#[count]`, `#[count(..)]`, `#[count_distinct(..)]`, `#[sum(..)]`, `#[avg(..)]`, `#[min(..)]`, `#[max(..)]`)",
        )
    })?;

    Ok(Part {
        ident,
        ty: &field.ty,
        kind,
        target,
    })
}

fn parts(input: &DeriveInput) -> syn::Result<Vec<Part<'_>>> {
    let Data::Struct(data) = &input.data else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "Aggregate can only be derived for structs",
        ));
    };
    let Fields::Named(named) = &data.fields else {
        return Err(syn::Error::new_spanned(
            &input.ident,
            "Aggregate requires a struct with named fields",
        ));
    };

    named.named.iter().map(part).collect()
}

/// The expansion.
pub fn derive(input: DeriveInput) -> syn::Result<TokenStream> {
    model::reject_generics(&input, "Aggregate")?;

    let ms = model::support_path(&input)?;
    let parts = parts(&input)?;
    let ident = &input.ident;
    let vis = &input.vis;
    let row = format_ident!("__R");
    let mut params = Vec::new();
    let mut markers = Vec::new();
    let mut bounds = Vec::new();
    let mut keys = Vec::new();
    let mut projection = Vec::new();
    let mut reads = Vec::new();
    let mut handles = Vec::new();
    let mut field_keys = Vec::new();
    let mut kinds = Vec::new();

    for (k, part) in parts.iter().enumerate() {
        let fi = part.ident;
        let ty = part.ty;
        let name = fi.to_string();
        let name = name.trim_start_matches("r#");
        let handle = const_ident(fi);
        let doc = format!("The `{name}` field's expression, for `having` and `order_by`.");
        let source = match &part.target {
            None => quote!(#ms::SourceId(0)),
            Some(target) => {
                let kind = format_ident!("__N{k}");
                let at = match &target.at {
                    Some(n) => quote!(#ms::At<#n>),
                    None => {
                        let at = format_ident!("__I{k}");
                        params.push(quote!(#at));
                        quote!(#at)
                    }
                };
                let entity = &target.entity;

                bounds.push(quote_spanned!(entity.span()=> #row: #ms::PartOf<#entity, #at, #kind>));
                if matches!(part.kind, Kind::Key | Kind::Column) {
                    let shape = if option_inner(ty).is_some() {
                        quote!(#ms::Opt)
                    } else {
                        quote!(#ms::Plain)
                    };

                    bounds.push(quote_spanned!(ty.span()=> #kind: #ms::Admits<#shape>));
                }

                params.push(quote!(#kind));
                markers.push(quote!((#at, #kind)));
                quote!(<#row as #ms::PartOf<#entity, #at, #kind>>::ID)
            }
        };
        let column = part
            .target
            .as_ref()
            .map(|t| {
                let entity = &t.entity;

                column_path(&quote!(#entity), &t.column)
            })
            .unwrap_or_default();

        kinds.push(match (&part.kind, &part.target) {
            (Kind::Key | Kind::Column, Some(target)) => {
                let entity = &target.entity;
                let at = match &target.at {
                    Some(n) => quote!(#ms::Option::Some(#n)),
                    None => quote!(#ms::Option::None),
                };
                let make = match part.kind {
                    Kind::Key => quote!(grouped),
                    _ => quote!(determined),
                };

                quote!(#ms::GroupField::#make(
                    #name,
                    <#entity as #ms::Relation>::TABLE,
                    #column.name(),
                    #at,
                ))
            }
            _ => quote!(#ms::GroupField::aggregate(#name)),
        });
        handles.push(quote! {
            #[doc = #doc]
            #vis const #handle: #ms::Expr<#ty, #ms::Out<Self>> =
                #ms::output_field::<#ty, Self>(#name);
        });
        match &part.kind {
            Kind::Key | Kind::Column => {
                let key = quote_spanned!(ty.span()=> #ms::group_key(#column, #source));
                let nullable = option_inner(ty).is_some();

                field_keys.push(quote!(#ms::FieldKey::column(&#column, #nullable)));

                if matches!(part.kind, Kind::Key) {
                    keys.push(key.clone());
                }

                projection.push(key);
                reads.push(quote_spanned! {ty.span()=>
                    let #fi: #ty = #ms::ReadAs::<#ty>::read_as(&#column, row, index)?;
                    index += 1;
                });
            }
            Kind::Rows | Kind::Aggregate(_) => {
                field_keys.push(quote_spanned!(ty.span()=> #ms::FieldKey::scalar::<#ty>()));

                let expr = match &part.kind {
                    Kind::Aggregate(function) => quote!(#ms::#function(#column)),
                    _ => quote!(#ms::count_all()),
                };

                projection
                    .push(quote_spanned!(ty.span()=> #ms::field_at::<#ty, _>(#expr, #source)));
                reads.push(quote_spanned! {ty.span()=>
                    let #fi = <#ty as #ms::ScalarColumn>::from_value(
                        row.get(index, <#ty as #ms::ScalarColumn>::SQL_TYPE)?,
                    )?;
                    index += 1;
                });
            }
        }
    }

    let idents = parts.iter().map(|p| p.ident);
    let names = parts
        .iter()
        .map(|p| p.ident.to_string().trim_start_matches("r#").to_owned());

    Ok(quote! {
        impl #ident {
            #(#handles)*
        }

        impl #ms::FromRow for #ident {
            const ROW_KIND: #ms::RowKind = #ms::RowKind::Groups(&[#(#kinds),*]);

            #[allow(unused_assignments, reason = "the last field's width is not needed")]
            fn from_row(row: &dyn #ms::Row) -> #ms::Result<Self, #ms::ResultError> {
                let mut index = 0usize;
                #(#reads)*
                #ms::Result::Ok(Self { #(#idents),* })
            }
        }

        impl #ms::CursorRows for #ident {
            const KEYS: #ms::Option<#ms::SourceKeys> = #ms::Option::None;
        }

        impl<#row, #(#params),*> #ms::Aggregated<#row, (#(#markers,)*)> for #ident
        where
            #(#bounds,)*
        {
            const FIELDS: &'static [&'static str] = &[#(#names),*];
            const FIELD_KEYS: &'static [#ms::FieldKey] = &[#(#field_keys),*];

            fn group_by() -> #ms::Vec<#ms::ExprNode> {
                #ms::Vec::from([#(#keys),*])
            }

            fn projection() -> #ms::Vec<#ms::ExprNode> {
                #ms::Vec::from([#(#projection),*])
            }
        }
    })
}
