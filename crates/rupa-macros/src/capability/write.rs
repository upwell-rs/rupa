//! The pieces of a write-shape impl: column names, values, checks, bounds
//! and keys.

use proc_macro2::{Span, TokenStream};
use quote::{quote, quote_spanned};
use syn::spanned::Spanned;
use syn::{Generics, Path};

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

/// `generics`, with each field of `fields` whose type (or `Option`'s inner
/// type, for a patch's non-id field) mentions a type or const parameter
/// bounded to match `entity`'s field of that name, through its
/// `FieldColumn` projection: `FieldIs` for the value it writes, and
/// `IdArg` for a key field.
pub(crate) fn bounded(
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
pub(super) fn write_key(ms: &TokenStream, entity: &TokenStream, fields: &[Field]) -> TokenStream {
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
