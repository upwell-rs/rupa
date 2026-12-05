//! The column items shared by `#[derive(Entity)]` and `table!`: one typed
//! handle constant per field, and the [`ColumnMeta`](rupa_core::ColumnMeta)
//! expression describing it, so both produce the same columns.

use std::collections::HashMap;

use proc_macro2::{Span, TokenStream};
use quote::{format_ident, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Ident, WherePredicate};

use crate::model::{self, Kind, const_ident, known_scalar, option_inner};
use crate::query::respan;

/// Prefix of the hidden associated constants the macros emit next to the
/// column handles.
pub const RESERVED: &str = "__RUPA_";

/// Rejects fields whose handle constants would collide with each other or
/// with the hidden ones.
pub fn check_handles(owner: &Ident, fields: &[model::Field], what: &str) -> syn::Result<()> {
    let mut handles = HashMap::new();
    let mut hashes = HashMap::new();

    for f in fields {
        if let Some(earlier) = hashes.insert(field_hash(&f.ident), &f.ident) {
            return Err(syn::Error::new(
                f.ident.span(),
                format!(
                    "fields `{earlier}` and `{}` of `{owner}` have the same name hash, which `{what}` \
                     keys their projections by; rename one",
                    f.ident
                ),
            ));
        }

        let handle = const_ident(&f.ident).to_string();

        if handle.starts_with(RESERVED) {
            return Err(syn::Error::new(
                f.ident.span(),
                format!(
                    "field `{}` would get the column handle `{owner}::{handle}`, which `{what}` reserves; rename it",
                    f.ident
                ),
            ));
        }

        if let Some(earlier) = handles.insert(handle.clone(), &f.ident) {
            return Err(syn::Error::new(
                f.ident.span(),
                format!(
                    "fields `{earlier}` and `{}` would both get the column handle `{owner}::{handle}`; rename one",
                    f.ident
                ),
            ));
        }
    }

    Ok(())
}

/// The FNV-1a hash of `field`'s name, without `r#`: the `H` of the
/// `FieldColumn<H>` projection of the entity field of that name.
pub fn field_hash(field: &Ident) -> u64 {
    let name = field.to_string();

    name.trim_start_matches("r#")
        .bytes()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}

/// `<entity as FieldColumn<H>>`, the projection of `entity`'s field named
/// like `field`, spanned at `field`.
pub fn field_column(ms: &TokenStream, entity: &TokenStream, field: &Ident) -> TokenStream {
    let hash = proc_macro2::Literal::u64_suffixed(field_hash(field));

    quote_spanned!(field.span()=> <#entity as #ms::FieldColumn<#hash>>)
}

/// The where predicate `predicate`, every token spanned at `span`: a
/// generic field's bound, which rustc then reports at the field when an
/// instantiation fails it, rather than at the derive.
pub fn bound_at(span: Span, predicate: TokenStream) -> WherePredicate {
    syn::parse2(respan(&predicate, span)).expect("a where predicate")
}

/// The `ColumnMeta` of field `f`, built from its handle constant on `Self`.
pub fn meta(ms: &TokenStream, f: &model::Field) -> TokenStream {
    let (handle, name) = (const_ident(&f.ident), &f.name);
    let mut meta = quote_spanned!(f.span()=> Self::#handle.meta(#name));

    if f.id {
        meta = quote!(#meta.primary_key());
    }

    if f.generated {
        let generated = if f.identity {
            quote!(#ms::Generated::Identity)
        } else {
            quote!(#ms::Generated::Database)
        };
        meta = quote!(#meta.generated(#generated));
    }

    if let Some(target) = &f.references {
        meta = quote_spanned! {target.span()=>
            #meta.references(#ms::Reference {
                table: <#target as #ms::Relation>::TABLE,
                columns: <#target as #ms::Relation>::ID_COLUMNS,
            })
        };
    }

    meta
}

/// The typed column handle constant of field `f`, with the kind its type
/// selects at compile time, or the one `#[column(scalar|json)]` forces.
pub fn handle(
    ms: &TokenStream,
    owner: &Ident,
    vis: &syn::Visibility,
    f: &model::Field,
) -> TokenStream {
    let (ty, column, name) = (&f.ty, &f.column, &f.name);
    let handle = const_ident(&f.ident);
    let doc = format!("The `{name}` column.");
    let docs = &f.docs;
    let Stored {
        kind,
        encoding,
        selection,
    } = stored(ms, owner, vis, f);

    quote_spanned! {f.ident.span()=>
        #selection

        #[doc = #doc]
        #(#docs)*
        #[allow(dead_code, reason = "a derived handle exists for every field, used or not")]
        #vis const #handle: #ms::Column<#owner, #ty, #kind> = #ms::Column::with_encoding_in(<#owner as #ms::Relation>::TABLE, #column, #encoding);
    }
}

/// How a field is stored: its handle's kind, its encoding, and the
/// constant that selects the encoding when the type alone can't tell.
struct Stored {
    kind: TokenStream,
    encoding: TokenStream,
    selection: TokenStream,
}

fn stored(ms: &TokenStream, owner: &Ident, vis: &syn::Visibility, f: &model::Field) -> Stored {
    let (ty, name) = (&f.ty, &f.name);
    let handle = const_ident(&f.ident);
    let scalar = (
        quote!(#ms::Scalar),
        quote!(#ms::Encoding::of::<#ms::ScalarCodec<#ty>>()),
    );
    let mut selection = TokenStream::new();
    let (kind, encoding) = match (f.kind, option_inner(ty)) {
        (Kind::Scalar, _) => scalar,
        (Kind::Infer, _) if known_scalar(ty) => scalar,
        (Kind::Json, Some(inner)) => (
            quote!(#ms::JsonKind),
            quote!(#ms::Encoding::of::<#ms::NullableJsonCodec<#inner>>()),
        ),
        (Kind::Json, None) => (
            quote!(#ms::JsonKind),
            quote!(#ms::Encoding::of::<#ms::JsonCodec<#ty>>()),
        ),
        (Kind::Infer, _) => {
            let selected = format_ident!("{RESERVED}{handle}_ENCODING", span = f.ident.span());
            let message = format!(
                "field `{name}` of `{owner}` can't be stored in a column: its type must implement \
                 `ScalarColumn` (a scalar column) or `Serialize + DeserializeOwned` (a JSON column)"
            );

            selection = quote_spanned! {ty.span()=>
                #[doc(hidden)]
                #[allow(dead_code, reason = "read by the handle's type and value")]
                #vis const #selected: #ms::Option<#ms::Encoding<#ty>> = {
                    #[allow(unused_imports)]
                    use #ms::NoEncoding as _;

                    #ms::select_encoding(
                        <#ms::ScalarSelect<#ty>>::ENCODING,
                        <#ms::NullableJsonSelect<#ty>>::ENCODING,
                        <#ms::JsonSelect<#ty>>::ENCODING,
                    )
                };
            };

            (
                quote_spanned!(ty.span()=> <#ms::Stored<{ #ms::is_json_encoding(#owner::#selected) }> as #ms::Kinded>::Kind),
                quote_spanned! {ty.span()=>
                    match #owner::#selected {
                        #ms::Option::Some(encoding) => encoding,
                        #ms::Option::None => ::core::panic!(#message),
                    }
                },
            )
        }
    };

    Stored {
        kind,
        encoding,
        selection,
    }
}

/// The handle struct of `owner` (`{Owner}Fields`): one field per column,
/// with the field's own name and span, holding the column as a source of
/// a join or a model; and `owner`'s `Handles` impl. Emitted next to the
/// handle constants of [`handle`], whose encoding selections it reads.
///
/// Both sit in an anonymous `const _` block: the struct keeps a readable
/// name for rustc's errors and hovers, adds nothing to the user's module,
/// and is reached only as `<Owner as Handles>::Fields`. So do the
/// `FieldColumn` projections of each field, by its name's hash.
pub fn handles(
    ms: &TokenStream,
    owner: &Ident,
    vis: &syn::Visibility,
    fields: &[model::Field],
) -> TokenStream {
    let types = fields.iter().map(|f| &f.ty);
    let name = model::handles_ident(owner, quote!(#vis #(#types)*));
    let doc = format!(
        "The column handles of `{owner}` as one source of a join or a model. Generated code's; not public API."
    );
    let kinds: Vec<_> = fields
        .iter()
        .map(|f| stored(ms, owner, vis, f).kind)
        .collect();
    let members = fields.iter().zip(&kinds).map(|(f, kind)| {
        let (ident, ty) = (&f.ident, &f.ty);
        let doc = format!("The `{}` column.", f.name);

        quote_spanned! {ident.span()=>
            #[doc = #doc]
            pub #ident: #ms::Column<#ms::InJoin, #ty, #kind>
        }
    });
    let projections = fields.iter().zip(&kinds).map(|(f, kind)| {
        let ty = &f.ty;
        let hash = proc_macro2::Literal::u64_suffixed(field_hash(&f.ident));

        quote! {
            impl #ms::FieldColumn<#hash> for #owner {
                type Value = #ty;
                type Column = #ms::Column<#owner, #ty, #kind>;
            }
        }
    });
    let inits = fields.iter().map(|f| {
        let (ident, handle) = (&f.ident, const_ident(&f.ident));

        quote_spanned!(ident.span()=> #ident: #owner::#handle.in_source(source))
    });

    quote! {
        const _: () = {
            #[doc = #doc]
            #[doc(hidden)]
            #[allow(dead_code, reason = "generated for every table, used or not")]
            #[derive(::core::clone::Clone, ::core::marker::Copy, ::core::fmt::Debug)]
            #vis struct #name {
                #(#members,)*
            }

            impl #name {
                /// The handles of source `source`.
                const fn at(source: #ms::SourceId) -> Self {
                    Self { #(#inits,)* }
                }
            }

            impl #ms::Handles for #owner {
                type Fields = #name;

                const FIELDS: #name = #name::at(#ms::SourceId(0));

                fn fields(source: #ms::SourceId) -> #name {
                    #name::at(source)
                }
            }

            #(#projections)*
        };
    }
}

/// The `__RUPA_INSERT_REQUIRED` constant: the fields an `Insertable` struct
/// must provide, each with the message reported when it does not.
pub fn insert_required(
    owner: &Ident,
    vis: &syn::Visibility,
    fields: &[model::Field],
) -> TokenStream {
    let required = fields
        .iter()
        .filter(|f| !f.generated && option_inner(&f.ty).is_none())
        .map(|f| {
            let name = &f.name;
            let message = format!(
                "this Insertable struct is missing field `{name}` of `{owner}`, which is neither nullable nor generated; \
                 add the field, or mark it `#[column(generated)]` on `{owner}` if the database supplies it"
            );

            quote!((#name, #message))
        });

    quote! {
        #[doc(hidden)]
        #vis const __RUPA_INSERT_REQUIRED: &'static [(&'static str, &'static str)] = &[#(#required,)*];
    }
}
