//! The paths of generated code, and the names of database objects in it.

use proc_macro2::TokenStream;
use quote::quote;
use rupa_schema_syntax::{ObjectName, TypeKind};
use syn::Path;

/// Where generated code finds rupa.
pub struct Paths {
    /// The crate, `::rupa` unless `#[rupa(crate = path)]` says otherwise.
    pub root: TokenStream,
    /// `rupa::migrate`.
    pub migrate: TokenStream,
    /// The parts of a schema step.
    pub schema: TokenStream,
}

impl Paths {
    pub fn new(krate: Option<&Path>) -> Self {
        let root = match krate {
            Some(path) => quote!(#path),
            None => quote!(::rupa),
        };

        Self {
            migrate: quote!(#root::migrate),
            schema: quote!(#root::migrate::schema),
            root,
        }
    }

    /// The `TableRef` of `table`.
    pub fn table(&self, table: &ObjectName) -> TokenStream {
        let root = &self.root;
        let name = &table.name;

        match &table.schema {
            Some(schema) => quote! {
                #root::__macro_support::TableRef::with_schema(#schema, #name)
            },
            None => quote!(#root::__macro_support::TableRef::new(#name)),
        }
    }

    /// The `TypeRef` of `ty`.
    pub fn ty(&self, ty: &ObjectName) -> TokenStream {
        let schema = &self.schema;
        let name = &ty.name;
        let within = ty.schema.as_ref().map(|within| quote!(.in_schema(#within)));

        quote!(#schema::TypeRef::named(#name) #within)
    }

    /// The `TypeName` of `ty`, quoted for SQL.
    pub fn type_name(&self, ty: &ObjectName) -> TokenStream {
        let root = &self.root;
        let name = &ty.name;
        let quoted = ty.quoted();
        let within = match &ty.schema {
            Some(within) => quote!(::core::option::Option::Some(#within)),
            None => quote!(::core::option::Option::None),
        };

        quote!(#root::__macro_support::TypeName::new(#within, #name, #quoted))
    }

    /// The `TypeKind` of `kind`.
    pub fn kind(&self, kind: TypeKind) -> syn::Result<TokenStream> {
        let schema = &self.schema;

        match kind {
            TypeKind::Enum => Ok(quote!(#schema::TypeKind::Enum)),
            TypeKind::Composite => Ok(quote!(#schema::TypeKind::Composite)),
            _ => Err(unknown("kind of type")),
        }
    }
}

/// The error for something the syntax has and this crate can't write yet.
pub fn unknown(what: &str) -> syn::Error {
    syn::Error::new(
        proc_macro2::Span::call_site(),
        format!("this version of rupa-macros does not know this {what}"),
    )
}
