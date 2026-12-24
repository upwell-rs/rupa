//! The pieces of a write-shape impl: column names, values, checks, bounds
//! and keys.

use proc_macro2::{Span, TokenStream};
use quote::{ToTokens, quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Generics, Ident, Path, Type};

use crate::column;
use crate::model::{self, Field, column_path, option_inner};

/// The name of `f`'s column of `entity`, as a constant expression.
pub(super) fn column_name(entity: &TokenStream, f: &Field) -> TokenStream {
    let c = column_path(entity, &f.ident);

    quote!(#c.name())
}

/// `f`'s value in `value`, encoded as entity `entity`'s own field stores it,
/// borrowed where the encoding allows.
pub(super) fn own_value(entity: &TokenStream, f: &Field, value: TokenStream) -> TokenStream {
    let c = column_path(entity, &f.ident);

    quote!(#c.encode_ref(#value))
}

/// Like [`own_value`], for a companion struct: the value is checked to have
/// the entity field's type (with a targeted diagnostic) before encoding.
pub(super) fn checked_value(
    ms: &TokenStream,
    entity: &TokenStream,
    f: &Field,
    ty: &syn::Type,
    value: TokenStream,
) -> TokenStream {
    encoded(ms, &column_path(entity, &f.ident), f.span(), ty, value)
}

/// `value`, of type `ty`, encoded as `column`'s entity field stores it and
/// checked to have that field's type, which is reported at `span`.
pub(crate) fn encoded(
    ms: &TokenStream,
    column: &TokenStream,
    span: Span,
    ty: &syn::Type,
    value: TokenStream,
) -> TokenStream {
    quote_spanned!(span=> #ms::write_ref::<#ty, _>(&#column, #value))
}

/// Compile-time check that `f` (of type `ty`) is a field of `entity` with that type.
pub(super) fn field_check(
    ms: &TokenStream,
    entity: &Path,
    f: &Field,
    ty: &syn::Type,
) -> TokenStream {
    let c = column_path(&quote!(#entity), &f.ident);
    quote_spanned!(f.span()=> #ms::assert_field_type::<#ty, _>(&#c);)
}

/// What [`bounded`] reads of a write shape's field.
pub(crate) struct BoundField<'f> {
    /// The entity field it writes.
    pub(crate) column: &'f Ident,
    pub(crate) ty: &'f Type,
    /// Whether it is part of the key.
    pub(crate) id: bool,
}

impl<'f> From<&'f Field> for BoundField<'f> {
    fn from(field: &'f Field) -> Self {
        Self {
            column: &field.ident,
            ty: &field.ty,
            id: field.id,
        }
    }
}

/// What the `Option` of a write shape's field means.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum OptionField {
    /// A nullable column: the `Option` is part of the column's type.
    Nullable,
    /// A patch's change, `None` for none: the column has the inner type.
    /// Only a key field's type is the column's own.
    Patch,
}

/// `generics`, with each field of `fields` whose type (or `Option`'s inner
/// type, for a patch's non-id field) mentions a type or const parameter
/// bounded to match `entity`'s field of that name, through its
/// `FieldColumn` projection: `FieldIs` for the value it writes, and
/// `IdArg` for a key field.
pub(crate) fn bounded<'f>(
    ms: &TokenStream,
    generics: &Generics,
    entity: &Path,
    fields: impl IntoIterator<Item = BoundField<'f>>,
    option: OptionField,
) -> Generics {
    let params = model::type_params(generics);
    let mut bounded = generics.clone();
    let target = quote!(#entity);

    for f in fields {
        let ty = option_inner(f.ty).filter(|_| option == OptionField::Patch && !f.id);
        let ty = ty.unwrap_or(f.ty);

        if !model::mentions_param(ty, &params) {
            continue;
        }

        let projection = column::field_column(ms, &target, f.column);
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
pub(super) fn write_key(ms: &TokenStream, entity: &TokenStream, fields: &[Field]) -> TokenStream {
    let parts = fields.iter().filter(|f| f.id).map(|f| {
        let (fi, c) = (&f.ident, column_path(entity, &f.ident));

        quote!(#ms::write_key_part(&#c, &self.#fi, key)?;)
    });

    write_key_fn(ms, parts)
}

/// `Updatable::write_key`, of the statements `parts` that each write one
/// part of the key to the writer `key`.
pub(crate) fn write_key_fn(
    ms: &TokenStream,
    parts: impl Iterator<Item = TokenStream>,
) -> TokenStream {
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

/// The const expression that panics, at `span`, unless `names` and the rows
/// `links` join hold every field an insert of `entity` needs.
pub(crate) fn required_check(
    ms: &TokenStream,
    entity: &Path,
    names: impl Iterator<Item = impl ToTokens>,
    links: &[TokenStream],
    span: Span,
) -> TokenStream {
    quote_spanned! {span=>
        match #ms::missing_insert_field(
            <#entity>::__RUPA_INSERT_REQUIRED,
            &[#(#names),*],
            <#entity as #ms::Relation>::COLUMNS,
            &[#(#links),*],
        ) {
            ::core::option::Option::Some(message) => ::core::panic!("{}", message),
            ::core::option::Option::None => {}
        }
    }
}

/// The const statement that panics with `message`, at `span`, unless the
/// `#[id]` fields `names` are `entity`'s id fields.
pub(crate) fn id_check(
    ms: &TokenStream,
    entity: &Path,
    names: impl Iterator<Item = impl ToTokens>,
    message: &str,
    span: Span,
) -> TokenStream {
    quote_spanned! {span=>
        if !#ms::is_id_fields(<#entity as #ms::Relation>::COLUMNS, &[#(#names),*]) {
            ::core::panic!(#message)
        }
    }
}

/// What [`id_check`] says about the `#[id]` fields of the struct `ident`.
pub(crate) fn ids_message(ident: &Ident) -> String {
    format!(
        "the `#[id]` fields of `{ident}` must be the id fields of the entity, all of them, in the \
         entity's order"
    )
}
