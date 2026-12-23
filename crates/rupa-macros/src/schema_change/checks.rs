//! The checks that each Rust type in a migration is the column type its name
//! says, which is all the build script knows of it.

use proc_macro2::TokenStream;
use quote::{quote, quote_spanned};
use rupa_schema_syntax::{
    Body, ColumnType, Created, Known, Step, TypeChange, Written, option_inner, vec_inner,
};
use syn::Type;
use syn::spanned::Spanned as _;

use super::names::{Paths, unknown};

const WRONG: &str = "this type is another column type than its name says, which is all that \
                     generating a schema knows of it; write the type itself";

const NOT_NULL: &str = "this type admits NULL but is not written as an `Option`";

/// The column types `step` holds.
pub fn types(step: &Step) -> Vec<&ColumnType> {
    match step {
        Step::CreateTable(table) => table.columns.iter().map(|column| &column.ty).collect(),
        Step::AddColumn { column, .. } => vec![&column.ty],
        Step::CreateType(ty) => match &ty.created {
            Created::Composite(fields) => fields.iter().map(|(_, ty)| ty).collect(),
            _ => Vec::new(),
        },
        Step::AlterType { change, .. } => match change.as_ref() {
            TypeChange::AddField { ty, .. } | TypeChange::ChangeField { ty, .. } => vec![ty],
            _ => Vec::new(),
        },
        _ => Vec::new(),
    }
}

/// The checks of every type `body` names.
pub fn all(body: &Body, paths: &Paths) -> syn::Result<Vec<TokenStream>> {
    let mut checks = Vec::new();

    for ty in body.steps.iter().flat_map(types) {
        if let Written::Rust {
            ty: written, known, ..
        } = &ty.written
        {
            nullable(written, ty.nullable, paths, &mut checks);
            same(
                option_inner(written).unwrap_or(written),
                known,
                paths,
                &mut checks,
            )?;
        }
    }

    Ok(checks)
}

/// Checks that `ty` admits `NULL` only if it is an `Option`.
fn nullable(ty: &Type, nullable: bool, paths: &Paths, checks: &mut Vec<TokenStream>) {
    let root = &paths.root;

    if !nullable {
        checks.push(quote_spanned! {ty.span()=>
            const _: () = ::core::assert!(
                !<#ty as #root::__macro_support::ScalarColumn>::NULLABLE,
                #NOT_NULL
            );
        });
    }
}

/// Checks that `ty` is what its name says, `known`, and so are the types it is
/// made of.
fn same(ty: &Type, known: &Known, paths: &Paths, checks: &mut Vec<TokenStream>) -> syn::Result<()> {
    let root = &paths.root;
    let scalar = quote!(#root::__macro_support::ScalarColumn);
    let expected = match (known, vec_inner(ty)) {
        (Known::Array(inner), Some(element)) => {
            same(
                option_inner(element).unwrap_or(element),
                inner,
                paths,
                checks,
            )?;

            quote!(<::std::vec::Vec<#element> as #scalar>::COLUMN_TYPE)
        }
        (Known::EnumSet(ident), _) => {
            quote!(<::enumset::EnumSet<#ident> as #scalar>::COLUMN_TYPE)
        }
        (Known::Created(ident), _) => quote!(<#ident as #scalar>::COLUMN_TYPE),
        _ => column_type(known, paths)?,
    };

    checks.push(quote_spanned! {ty.span()=>
        const _: () = ::core::assert!(
            <#ty as #scalar>::COLUMN_TYPE.same(#expected),
            #WRONG
        );
    });

    Ok(())
}

/// The core `ColumnType` a name stands for.
fn column_type(known: &Known, paths: &Paths) -> syn::Result<TokenStream> {
    let schema = &paths.schema;
    let ty = match known {
        Known::Bool => quote!(Bool),
        Known::I16 => quote!(SmallInt),
        Known::I32 => quote!(Int),
        Known::I64 => quote!(BigInt),
        Known::F32 => quote!(Real),
        Known::F64 => quote!(Double),
        Known::Text => quote!(Text),
        Known::VarChar(length) => quote!(VarChar(#length)),
        Known::Bytes => quote!(Bytes),
        Known::VarBinary(length) => quote!(VarBinary(#length)),
        Known::Binary(length) => quote!(Binary(#length)),
        Known::Decimal {
            precision, scale, ..
        } => quote!(Decimal { precision: #precision, scale: #scale }),
        Known::Uuid => quote!(Uuid),
        Known::Date => quote!(Date),
        Known::Time => quote!(Time),
        Known::Timestamp => quote!(Timestamp),
        Known::TimestampTz => quote!(TimestampTz),
        Known::Json => quote!(Json),
        _ => return Err(unknown("column type")),
    };

    Ok(quote!(#schema::ColumnType::#ty))
}
