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
//!
//! A shape may have type and const parameters. A field whose type mentions
//! one can't be checked where the shape is declared, so the impl bounds it
//! instead: its type must match the entity field of the same name, named
//! through the entity's `FieldColumn` projection. `NewUser<String>` and
//! `NewUser<&str>` are then both insert shapes of `User`, and
//! `NewUser<i64>` is refused where it is used, at the field.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::meta::ParseNestedMeta;
use syn::spanned::Spanned;
use syn::{DeriveInput, Generics, Ident, Path};

use crate::column;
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

/// The name of `f`'s column of `entity`, as a constant expression.
fn column_name(entity: &TokenStream, f: &Field) -> TokenStream {
    let c = column_path(entity, &f.ident);

    quote!(#c.name())
}

/// `f`'s value in `value`, encoded as entity `entity`'s own field stores it,
/// borrowed where the encoding allows.
fn own_value(entity: &TokenStream, f: &Field, value: TokenStream) -> TokenStream {
    let c = column_path(entity, &f.ident);

    quote!(#c.encode_ref(#value))
}

/// Like [`own_value`], for a companion struct: the value is checked to have
/// the entity field's type (with a targeted diagnostic) before encoding.
fn checked_value(
    ms: &TokenStream,
    entity: &TokenStream,
    f: &Field,
    ty: &syn::Type,
    value: TokenStream,
) -> TokenStream {
    let c = column_path(entity, &f.ident);

    quote_spanned!(f.span()=> #ms::write_ref::<#ty, _>(&#c, #value))
}

/// Compile-time check that `f` (of type `ty`) is a field of `entity` with that type.
fn field_check(ms: &TokenStream, entity: &Path, f: &Field, ty: &syn::Type) -> TokenStream {
    let c = column_path(&quote!(#entity), &f.ident);
    quote_spanned!(f.span()=> #ms::assert_field_type::<#ty, _>(&#c);)
}

/// `generics`, with each field of `fields` whose type (or `Option`'s inner
/// type, for a patch's non-id field) mentions a type or const parameter
/// bounded to match `entity`'s field of that name, through its
/// `FieldColumn` projection: `FieldIs` for the value it writes, and
/// `IdArg` for a key field.
fn bounded(
    ms: &TokenStream,
    generics: &Generics,
    entity: &Path,
    fields: &[Field],
    patch: bool,
) -> Generics {
    let params = model::type_params(generics);
    let mut bounded = generics.clone();
    let target = quote!(#entity);

    for f in fields {
        let ty = option_inner(&f.ty).filter(|_| patch && !f.id);
        let ty = ty.unwrap_or(&f.ty);

        if !model::mentions_param(ty, &params) {
            continue;
        }

        let projection = column::field_column(ms, &target, &f.ident);
        let predicates = &mut bounded.make_where_clause().predicates;

        predicates.push(column::bound_at(
            ty.span(),
            quote!(#projection::Column: #ms::FieldIs<#ty>),
        ));

        if f.id {
            predicates.push(column::bound_at(
                ty.span(),
                quote!(#ty: #ms::IdArg<#projection::Value>),
            ));
        }
    }

    bounded
}

/// `Updatable::write_key`: each `#[id]` field among `fields`, in field order,
/// written as a key of `entity`'s id field, borrowed.
fn write_key(ms: &TokenStream, entity: &TokenStream, fields: &[Field]) -> TokenStream {
    let parts = fields.iter().filter(|f| f.id).map(|f| {
        let (fi, c) = (&f.ident, column_path(entity, &f.ident));

        quote!(#ms::write_key_part(&#c, &self.#fi, key)?;)
    });

    quote! {
        fn write_key<'k>(
            &'k self,
            key: &mut #ms::KeyWriter<'k>,
        ) -> #ms::Result<(), #ms::KeyError> {
            #(#parts)*

            #ms::Result::Ok(())
        }
    }
}

/// `#[entity(insert)]`: the entity inserts itself, whole rows; generated
/// columns are left to the database.
fn own_insertable(ms: &TokenStream, ident: &Ident, span: Span, fields: &[Field]) -> TokenStream {
    let me = quote!(#ident);
    let written: Vec<_> = fields.iter().filter(|f| !f.generated).collect();
    let count = written.len();
    let names = written.iter().map(|f| column_name(&me, f));
    let values = written.iter().map(|f| {
        let fi = &f.ident;

        own_value(&me, f, quote!(&self.#fi))
    });

    quote_spanned! {span=>
        impl #ms::Insertable<#ident> for #ident {
            const INSERT_COLUMNS: &'static [&'static str] = &[#(#names),*];

            fn insert_values(&self) -> impl ::core::iter::Iterator<Item = #ms::ValueRef<'_>> {
                let values: [#ms::ValueRef<'_>; #count] = [#(#values),*];

                values.into_iter()
            }
        }
    }
}

/// `#[entity(update)]`: the entity writes itself back by id, every column
/// but the id and generated ones.
fn own_updatable(ms: &TokenStream, ident: &Ident, span: Span, fields: &[Field]) -> TokenStream {
    let me = quote!(#ident);
    let written: Vec<_> = fields.iter().filter(|f| !f.id && !f.generated).collect();
    let count = written.len();
    let names = written.iter().map(|f| column_name(&me, f));
    let values = written.iter().map(|f| {
        let fi = &f.ident;
        let value = own_value(&me, f, quote!(&self.#fi));

        quote!(#ms::Option::Some(#value))
    });
    let key = write_key(ms, &me, fields);

    quote_spanned! {span=>
        impl #ms::Updatable<#ident> for #ident {
            const SET_COLUMNS: &'static [&'static str] = &[#(#names),*];

            type Key = #ms::Keyed<<#ident as #ms::Entity>::Id>;

            #key

            fn update_values(
                &self,
            ) -> impl ::core::iter::Iterator<Item = #ms::Option<#ms::ValueRef<'_>>> {
                let values: [#ms::Option<#ms::ValueRef<'_>>; #count] = [#(#values),*];

                values.into_iter()
            }
        }
    }
}

/// The companion entity of the write-shape derive `derive`, from
/// `#[<attr>(entity = E)]`. Without one the derive is on an entity, whose
/// own shape is its `#[entity(..)]` flag `flag` instead.
fn shape_entity(
    input: &DeriveInput,
    derive: &str,
    attr: &str,
    flag: &str,
) -> syn::Result<(Path, Option<Ident>)> {
    let companion = model::companion(input, attr)?;

    if let Some(entity) = companion.entity {
        return Ok((entity, companion.from));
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

/// `From<&'a E> for Shape<'a>`, each field lent from the entity's
/// (`Lend`), for a shape with a lifetime; `From<E> for Shape`, each field
/// moved (`Take`), for one without. A patch's fields are each `Some`.
fn from_entity(
    ms: &TokenStream,
    input: &DeriveInput,
    generics: &Generics,
    entity: &Path,
    from: &Ident,
    fields: &[Field],
    patch: bool,
) -> syn::Result<TokenStream> {
    let ident = &input.ident;
    let lifetimes: Vec<_> = input.generics.lifetimes().collect();
    let source = Ident::new("__rupa_entity", Span::mixed_site());
    let lifetime = match lifetimes.as_slice() {
        [] => None,
        [lifetime] => Some(&lifetime.lifetime),
        _ => {
            return Err(syn::Error::new_spanned(
                from,
                "`from` converts `&'a Entity` into a shape with one lifetime, or an owned entity \
                 into a shape with none; this shape has several",
            ));
        }
    };
    let from_ty = match lifetime {
        Some(lifetime) => quote!(&#lifetime #entity),
        None => quote!(#entity),
    };
    let params = model::type_params(&input.generics);
    let mut generics = generics.clone();
    let target = quote!(#entity);

    for f in fields {
        let ty = option_inner(&f.ty).filter(|_| patch && !f.id);
        let ty = ty.unwrap_or(&f.ty);

        if !model::mentions_param(ty, &params) {
            continue;
        }

        let projection = column::field_column(ms, &target, &f.ident);
        let bound = match lifetime {
            Some(lifetime) => quote!(#ty: #ms::Lend<#lifetime, #projection::Value>),
            None => quote!(#projection::Value: ::core::convert::Into<#ty>),
        };
        let bound = column::bound_at(ty.span(), bound);

        generics.make_where_clause().predicates.push(bound);
    }

    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let ty_generics = input.generics.split_for_impl().1;
    let values = fields.iter().map(|f| {
        let (fi, ty) = (&f.ident, option_inner(&f.ty).filter(|_| patch && !f.id));
        let ty = ty.unwrap_or(&f.ty);
        let value = match lifetime {
            Some(_) => quote_spanned!(ty.span()=> <#ty as #ms::Lend<_>>::lend(&#source.#fi)),
            None if model::mentions_param(ty, &params) => {
                quote_spanned!(ty.span()=> ::core::convert::Into::<#ty>::into(#source.#fi))
            }
            None => quote_spanned!(ty.span()=> <#ty as #ms::Take<_>>::take(#source.#fi)),
        };

        match patch && !f.id {
            true => quote!(#fi: #ms::Option::Some(#value)),
            false => quote!(#fi: #value),
        }
    });

    Ok(quote! {
        #[automatically_derived]
        impl #impl_generics ::core::convert::From<#from_ty> for #ident #ty_generics #where_clause {
            fn from(#source: #from_ty) -> Self {
                Self { #(#values),* }
            }
        }
    })
}

/// An insert shape for the entity named by `#[insertable(entity = E)]`.
pub fn insertable(input: DeriveInput) -> syn::Result<TokenStream> {
    let (entity, from) = shape_entity(&input, "Insertable", "insertable", "insert")?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Insertable")?;
    let ident = &input.ident;
    let generics = bounded(&ms, &input.generics, &entity, &fields, false);
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let ty_generics = input.generics.split_for_impl().1;

    model::reject_column_attrs(&fields, "Insertable")?;
    if let Some(f) = fields.iter().find(|f| f.id) {
        return Err(syn::Error::new(
            f.ident.span(),
            "`#[id]` has no meaning on an Insertable struct; include the id field like any other, or leave it out if generated",
        ));
    }

    let target = quote!(#entity);
    let count = fields.len();
    let columns = fields.iter().map(|f| column_name(&target, f));
    let values = fields.iter().map(|f| {
        let fi = &f.ident;
        checked_value(&ms, &target, f, &f.ty, quote!(&self.#fi))
    });
    let names = fields.iter().map(|f| &f.name);
    let from = match &from {
        Some(from) => Some(from_entity(
            &ms, &input, &generics, &entity, from, &fields, false,
        )?),
        None => None,
    };

    Ok(quote! {
        #from

        impl #impl_generics #ms::Insertable<#entity> for #ident #ty_generics #where_clause {
            const INSERT_COLUMNS: &'static [&'static str] = &[#(#columns),*];

            fn insert_values(&self) -> impl ::core::iter::Iterator<Item = #ms::ValueRef<'_>> {
                let values: [#ms::ValueRef<'_>; #count] = [#(#values),*];

                values.into_iter()
            }
        }

        const _: () = match #ms::missing_insert_field(<#entity>::__RUPA_INSERT_REQUIRED, &[#(#names),*]) {
            ::core::option::Option::Some(message) => ::core::panic!("{}", message),
            ::core::option::Option::None => {}
        };
    })
}

/// A patch for the entity named by `#[updatable(entity = E)]`.
pub fn updatable(input: DeriveInput) -> syn::Result<TokenStream> {
    let (entity, from) = shape_entity(&input, "Updatable", "updatable", "update")?;
    let ms = model::support_path(&input)?;
    let fields = model::fields(&input, "Updatable")?;
    let ident = &input.ident;
    let generics = bounded(&ms, &input.generics, &entity, &fields, true);
    let (impl_generics, _, where_clause) = generics.split_for_impl();
    let ty_generics = input.generics.split_for_impl().1;

    model::reject_column_attrs(&fields, "Updatable")?;
    let target = quote!(#entity);
    let mut checks = Vec::new();
    let mut columns = Vec::new();
    let mut values = Vec::new();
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
        let value = checked_value(&ms, &target, f, inner, quote!(value));
        columns.push(column_name(&target, f));
        values.push(quote! {
            match &self.#fi {
                #ms::Option::Some(value) => #ms::Option::Some(#value),
                #ms::Option::None => #ms::Option::None,
            }
        });
    }

    let count = values.len();
    let (key_ty, key, id_assert) = if ids.is_empty() {
        (quote!(#ms::NoKey), quote!(), quote!())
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
            write_key(&ms, &target, &fields),
            quote!(if !#ms::is_id_fields(<#entity as #ms::Relation>::COLUMNS, &[#(#names),*]) { ::core::panic!(#message) }),
        )
    };

    let from = match &from {
        Some(from) => Some(from_entity(
            &ms, &input, &generics, &entity, from, &fields, true,
        )?),
        None => None,
    };

    Ok(quote! {
        #from

        impl #impl_generics #ms::Updatable<#entity> for #ident #ty_generics #where_clause {
            const SET_COLUMNS: &'static [&'static str] = &[#(#columns),*];

            type Key = #key_ty;

            #key

            fn update_values(
                &self,
            ) -> impl ::core::iter::Iterator<Item = #ms::Option<#ms::ValueRef<'_>>> {
                let values: [#ms::Option<#ms::ValueRef<'_>>; #count] = [#(#values),*];

                values.into_iter()
            }
        }

        const _: () = {
            #[allow(dead_code)]
            fn __rupa_check_fields #impl_generics () #where_clause {
                #(#checks)*
            }
            #id_assert
        };
    })
}
