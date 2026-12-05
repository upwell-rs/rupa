//! Entity capabilities: which statements an entity's table supports.
//!
//! The `get`, `insert`, `update_columns` and `delete` options of
//! `#[entity(..)]` each emit one marker trait impl on the entity
//! ([`EntityCapabilities`]); `update` emits none. `insert` also makes the entity an insert shape
//! for itself (`Insertable<E> for E`: whole rows, generated columns skipped),
//! and `update` makes it an update shape for itself (`Updatable<E> for E`:
//! whole rows written back by id).
//!
//! The write-shape derives, `Insertable` and `Updatable`, are the
//! capabilities a separate value brings for an entity: on a companion struct
//! (`#[insertable(entity = User)] struct NewUser`) the impl is
//! `Insertable<User> for NewUser`, and every field is checked to exist on
//! `User` with the same type. A shape says what a write looks like;
//! inserting through one also needs the entity's `insert` capability. On an
//! entity itself, the derives are refused in favour of the flags.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{DeriveInput, Ident, Path};

use crate::model::{self, Field, column_path, option_inner};

/// One entity capability: its `#[entity(..)]` option and what it emits.
#[derive(Clone, Copy, PartialEq, Eq)]
enum EntityCapability {
    Get,
    Insert,
    Update,
    UpdateColumns,
    Delete,
}

impl EntityCapability {
    const ALL: [Self; 5] = [
        Self::Get,
        Self::Insert,
        Self::Update,
        Self::UpdateColumns,
        Self::Delete,
    ];

    fn option(self) -> &'static str {
        match self {
            Self::Get => "get",
            Self::Insert => "insert",
            Self::Update => "update",
            Self::UpdateColumns => "update_columns",
            Self::Delete => "delete",
        }
    }

    /// Its marker trait; `update` has none, an update shape needing no
    /// capability.
    fn trait_name(self) -> Option<&'static str> {
        match self {
            Self::Get => Some("CanGet"),
            Self::Insert => Some("CanInsert"),
            Self::Update => None,
            Self::UpdateColumns => Some("CanUpdateColumns"),
            Self::Delete => Some("CanDelete"),
        }
    }
}

/// The capabilities an entity grants, each with the span of its option.
#[derive(Default)]
pub(crate) struct EntityCapabilities(Vec<(EntityCapability, Span)>);

impl EntityCapabilities {
    /// Records `m` if it is a capability option; `false` leaves it to the
    /// caller. A capability is a bare flag, given at most once.
    pub(crate) fn parse(&mut self, m: &ParseNestedMeta<'_>) -> syn::Result<bool> {
        let Some(capability) = EntityCapability::ALL
            .into_iter()
            .find(|c| m.path.is_ident(c.option()))
        else {
            return Ok(false);
        };

        if !m.input.is_empty() && !m.input.peek(syn::Token![,]) {
            return Err(m.error(format!(
                "`{}` is a flag and takes no value",
                capability.option()
            )));
        }

        if self.0.iter().any(|(c, _)| *c == capability) {
            return Err(m.error(format!("`{}` is given twice", capability.option())));
        }

        self.0.push((capability, m.path.span()));

        Ok(true)
    }

    /// One `impl Can* for #ident {}` per granted capability, spanned at its
    /// option, and the entity's own write shapes: `Insertable<Self>` for
    /// `insert`, `Updatable<Self>` for `update`.
    pub(crate) fn impls(&self, ms: &TokenStream, ident: &Ident, fields: &[Field]) -> TokenStream {
        self.0
            .iter()
            .map(|(c, span)| {
                let marker = c.trait_name().map(|name| {
                    let name = Ident::new(name, *span);

                    quote_spanned!(*span=> impl #ms::#name for #ident {})
                });
                let shape = match c {
                    EntityCapability::Insert => own_insertable(ms, ident, *span, fields),
                    EntityCapability::Update => own_updatable(ms, ident, *span, fields),
                    _ => TokenStream::new(),
                };

                quote!(#marker #shape)
            })
            .collect()
    }
}

/// The capability options, for `#[entity(..)]`'s unknown-option error.
pub(crate) const OPTIONS: &str = "`get`, `insert`, `update`, `update_columns`, `delete`";

/// A field's `(column name, encoded value)` pair, for entity `entity`.
fn assignment(entity: &TokenStream, f: &Field, value: TokenStream) -> TokenStream {
    let c = column_path(entity, &f.ident);
    quote!({ let column = #c; (column.name(), column.encode(#value)) })
}

/// Like [`assignment`], for a companion struct: the value is checked to have
/// the entity field's type (with a targeted diagnostic) before encoding.
fn checked_assignment(
    ms: &TokenStream,
    entity: &TokenStream,
    f: &Field,
    ty: &syn::Type,
    value: TokenStream,
) -> TokenStream {
    let c = column_path(entity, &f.ident);
    // `T` is given explicitly so a mismatch fails the `FieldIs` bound
    // (our diagnostic) instead of being inferred from the column's type.
    let checked = quote_spanned!(f.span()=> #ms::as_field::<#ty, _>(&#c, #value));
    quote!({ let column = #c; (column.name(), column.encode(#checked)) })
}

/// Compile-time check that `f` (of type `ty`) is a field of `entity` with that type.
fn field_check(ms: &TokenStream, entity: &Path, f: &Field, ty: &syn::Type) -> TokenStream {
    let c = column_path(&quote!(#entity), &f.ident);
    quote_spanned!(f.span()=> #ms::assert_field_type::<#ty, _>(&#c);)
}

/// `#[entity(insert)]`: the entity inserts itself, whole rows; generated
/// columns are left to the database.
fn own_insertable(ms: &TokenStream, ident: &Ident, span: Span, fields: &[Field]) -> TokenStream {
    let me = quote!(#ident);
    let pairs = fields.iter().filter(|f| !f.generated).map(|f| {
        let fi = &f.ident;
        assignment(&me, f, quote!(&self.#fi))
    });

    quote_spanned! {span=>
        impl #ms::Insertable<#ident> for #ident {
            fn insert_values(&self) -> #ms::Vec<(&'static str, #ms::Value)> {
                ::std::vec![#(#pairs),*]
            }
        }
    }
}

/// `#[entity(update)]`: the entity writes itself back by id, every column
/// but the id and generated ones.
fn own_updatable(ms: &TokenStream, ident: &Ident, span: Span, fields: &[Field]) -> TokenStream {
    let key = key_clone(ms, fields);
    let me = quote!(#ident);
    let pairs = fields.iter().filter(|f| !f.id && !f.generated).map(|f| {
        let fi = &f.ident;
        assignment(&me, f, quote!(&self.#fi))
    });

    quote_spanned! {span=>
        impl #ms::Updatable<#ident> for #ident {
            type Key = #ms::Keyed<<#ident as #ms::Entity>::Id>;

            fn key(&self) -> Self::Key {
                #key
            }

            fn update_values(&self) -> #ms::Vec<(&'static str, #ms::Value)> {
                ::std::vec![#(#pairs),*]
            }
        }
    }
}

/// The companion entity of the write-shape derive `derive`, from
/// `#[<attr>(entity = E)]`. Without one the derive is on an entity, whose
/// own shape is its `#[entity(..)]` flag `flag` instead.
fn shape_entity(input: &DeriveInput, derive: &str, attr: &str, flag: &str) -> syn::Result<Path> {
    if let Some(entity) = model::companion_entity(input, attr)? {
        return Ok(entity);
    }

    let message = match input.attrs.iter().any(|a| a.path().is_ident("entity")) {
        true => format!(
            "an entity is its own {flag} shape through the `{flag}` flag, not `#[derive({derive})]`: \
             write `#[entity(.., {flag})]` and drop `{derive}` from the derive"
        ),
        false => format!(
            "`#[derive({derive})]` needs the entity it writes: add `#[{attr}(entity = MyEntity)]`"
        ),
    };

    Err(syn::Error::new_spanned(&input.ident, message))
}

/// An insert shape for the entity named by `#[insertable(entity = E)]`.
pub fn insertable(input: DeriveInput) -> syn::Result<TokenStream> {
    let entity = shape_entity(&input, "Insertable", "insertable", "insert")?;
    model::reject_generics(&input, "Insertable")?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Insertable")?;
    let ident = &input.ident;

    model::reject_column_attrs(&fields, "Insertable")?;
    if let Some(f) = fields.iter().find(|f| f.id) {
        return Err(syn::Error::new(
            f.ident.span(),
            "`#[id]` has no meaning on an Insertable struct; include the id field like any other, or leave it out if generated",
        ));
    }

    let target = quote!(#entity);
    let pairs = fields.iter().map(|f| {
        let fi = &f.ident;
        checked_assignment(&ms, &target, f, &f.ty, quote!(&self.#fi))
    });
    let names = fields.iter().map(|f| &f.name);

    Ok(quote! {
        impl #ms::Insertable<#entity> for #ident {
            fn insert_values(&self) -> #ms::Vec<(&'static str, #ms::Value)> {
                ::std::vec![#(#pairs),*]
            }
        }

        const _: () = match #ms::missing_insert_field(<#entity>::__RUPA_INSERT_REQUIRED, &[#(#names),*]) {
            ::core::option::Option::Some(message) => ::core::panic!("{}", message),
            ::core::option::Option::None => {}
        };
    })
}

/// `Keyed(id)` of a value with the `#[id]` fields among `fields`: the field
/// for a single one, a tuple in field order for several. An update value owns
/// its key, so each part is cloned.
fn key_clone(ms: &TokenStream, fields: &[Field]) -> TokenStream {
    let parts: Vec<_> = fields
        .iter()
        .filter(|f| f.id)
        .map(|f| {
            let fi = &f.ident;
            quote!(#ms::Clone::clone(&self.#fi))
        })
        .collect();

    match parts.as_slice() {
        [part] => quote!(#ms::Keyed(#part)),
        parts => quote!(#ms::Keyed((#(#parts,)*))),
    }
}

/// A patch for the entity named by `#[updatable(entity = E)]`.
pub fn updatable(input: DeriveInput) -> syn::Result<TokenStream> {
    let entity = shape_entity(&input, "Updatable", "updatable", "update")?;
    model::reject_generics(&input, "Updatable")?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Updatable")?;
    let ident = &input.ident;

    model::reject_column_attrs(&fields, "Updatable")?;
    let target = quote!(#entity);
    let mut checks = Vec::new();
    let mut pushes = Vec::new();
    let mut ids = Vec::new();
    for f in &fields {
        let fi = &f.ident;
        if f.id {
            checks.push(field_check(&ms, &entity, f, &f.ty));
            ids.push(f);
            continue;
        }

        let Some(inner) = option_inner(&f.ty) else {
            return Err(syn::Error::new(
                f.span(),
                "patch fields must be `Option<_>`: `None` leaves the column unchanged, `Some(v)` sets it \
                 (for a nullable column use `Option<Option<_>>`)",
            ));
        };
        let pair = checked_assignment(&ms, &target, f, inner, quote!(value));
        pushes.push(quote! {
            if let #ms::Option::Some(value) = &self.#fi {
                values.push(#pair);
            }
        });
    }

    let (key_ty, key_fn, id_assert) = if ids.is_empty() {
        (quote!(#ms::NoKey), quote!(#ms::NoKey), quote!())
    } else {
        let names: Vec<_> = ids.iter().map(|f| &f.name).collect();
        let message = match names.as_slice() {
            [name] => format!(
                "the `#[id]` field `{name}` of `{ident}` must have the same name as the id field of the entity"
            ),
            _ => format!(
                "the `#[id]` fields of `{ident}` must be the id fields of the entity, all of them, in the entity's order"
            ),
        };
        (
            quote!(#ms::Keyed<<#entity as #ms::Entity>::Id>),
            key_clone(&ms, &fields),
            quote!(if !#ms::is_id_fields(<#entity as #ms::Relation>::COLUMNS, &[#(#names),*]) { ::core::panic!(#message) }),
        )
    };

    Ok(quote! {
        impl #ms::Updatable<#entity> for #ident {
            type Key = #key_ty;

            fn key(&self) -> Self::Key {
                #key_fn
            }

            fn update_values(&self) -> #ms::Vec<(&'static str, #ms::Value)> {
                let mut values = #ms::Vec::new();
                #(#pushes)*
                values
            }
        }

        const _: () = {
            #[allow(dead_code)]
            fn __rupa_check_fields() {
                #(#checks)*
            }
            #id_assert
        };
    })
}
