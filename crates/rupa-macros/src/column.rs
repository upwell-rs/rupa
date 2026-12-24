//! The column items shared by `#[derive(Entity)]` and `table!`: one typed
//! handle constant per field, and the [`ColumnMeta`](rupa_core::ColumnMeta)
//! expression describing it, so both produce the same columns.

use std::collections::HashMap;

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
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

/// The typed column handle constant of field `f`, of the kind its type
/// has, or the one `#[column(scalar)]` or `#[column(json)]` says.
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
    let Stored { kind, encoding } = stored(ms, f);

    quote_spanned! {f.ident.span()=>
        #[doc = #doc]
        #(#docs)*
        #[allow(dead_code, reason = "a derived handle exists for every field, used or not")]
        #vis const #handle: #ms::Column<#owner, #ty, #kind> = #ms::Column::with_encoding_in(<#owner as #ms::Relation>::TABLE, #column, #encoding);
    }
}

/// How a field is stored: its handle's kind and its encoding.
struct Stored {
    kind: TokenStream,
    encoding: TokenStream,
}

/// How field `f` is stored: as its attribute says, or else as its type
/// does. Everything that depends on the type is spanned at it, so a type
/// that is no column is reported there.
fn stored(ms: &TokenStream, f: &model::Field) -> Stored {
    let ty = &f.ty;
    let span = ty.span();

    match f.kind {
        Kind::Typed if !known_scalar(ty) => Stored {
            kind: quote_spanned!(span=> <#ms::Stored<{ <#ty as #ms::TypedField>::JSON }> as #ms::Kinded>::Kind),
            encoding: quote_spanned!(span=> <#ty as #ms::TypedField>::ENCODING),
        },
        Kind::Typed | Kind::Scalar => Stored {
            kind: quote!(#ms::Scalar),
            encoding: quote!(#ms::Encoding::of::<#ms::ScalarCodec<#ty>>()),
        },
        Kind::Json => Stored {
            kind: quote!(#ms::JsonKind),
            encoding: quote_spanned! {span=> {
                #[allow(unused_imports)]
                use #ms::NotOption as _;

                <#ty as #ms::JsonField<{ <#ms::IsOption<#ty>>::ANSWER }>>::ENCODING
            }},
        },
    }
}

/// The handle struct of `owner` (`{Owner}Fields`): one field per column,
/// with the field's own name and span, holding the column as a source of
/// a join or a model; and `owner`'s `Handles` impl. Emitted next to the
/// handle constants of [`handle`].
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
    let kinds: Vec<_> = fields.iter().map(|f| stored(ms, f).kind).collect();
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
