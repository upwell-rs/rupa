//! Names of database objects.

use proc_macro2::Ident;
use syn::ext::IdentExt as _;
use syn::meta::ParseNestedMeta;
use syn::parse::{Parse, ParseStream};
use syn::{LitStr, Token};

/// The name of a table or a type, `"name"` or `"schema"."name"`.
#[derive(Clone)]
#[non_exhaustive]
pub struct ObjectName {
    /// The schema, if one is given.
    pub schema: Option<LitStr>,
    /// The name within it.
    pub name: LitStr,
}

impl ObjectName {
    /// `name` in `schema`.
    pub const fn new(schema: Option<LitStr>, name: LitStr) -> Self {
        Self { schema, name }
    }

    /// The name as an SQL identifier, with its schema if one is given.
    pub fn quoted(&self) -> String {
        let quote = |part: &LitStr| format!("\"{}\"", part.value().replace('"', "\"\""));
        let name = quote(&self.name);

        match &self.schema {
            Some(schema) => format!("{}.{name}", quote(schema)),
            None => name,
        }
    }

    /// Refuses an empty name or schema.
    pub(crate) fn filled(self) -> syn::Result<Self> {
        for part in self.schema.iter().chain([&self.name]) {
            refuse_empty(part)?;
        }

        Ok(self)
    }
}

impl Parse for ObjectName {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let first: LitStr = input.parse()?;

        if input.parse::<Option<Token![.]>>()?.is_none() {
            return Ok(Self::new(None, first));
        }

        Ok(Self::new(Some(first), input.parse()?))
    }
}

/// A name in quotes, which is not empty.
pub(crate) fn quoted(input: ParseStream<'_>) -> syn::Result<LitStr> {
    let name = input.parse()?;

    refuse_empty(&name)?;

    Ok(name)
}

/// The name of a table or a type, whose parts are not empty.
pub(crate) fn object(input: ParseStream<'_>) -> syn::Result<ObjectName> {
    input.parse::<ObjectName>()?.filled()
}

/// The name of an existing column or field, an identifier or in quotes.
pub(crate) fn member(input: ParseStream<'_>) -> syn::Result<LitStr> {
    if input.peek(LitStr) {
        return quoted(input);
    }

    Ident::parse_any(input).map(|ident| of(&ident))
}

/// The name `ident` gives in the database, at its tokens.
pub(crate) fn of(ident: &Ident) -> LitStr {
    LitStr::new(&ident.unraw().to_string(), ident.span())
}

/// Refuses an empty name.
pub(crate) fn refuse_empty(name: &LitStr) -> syn::Result<()> {
    match name.value().is_empty() {
        true => Err(syn::Error::new(name.span(), "a name cannot be empty")),
        false => Ok(()),
    }
}

/// Refuses the option at `meta` if `given` already holds it.
pub(crate) fn once<T>(meta: &ParseNestedMeta<'_>, given: Option<&T>) -> syn::Result<()> {
    match given {
        Some(_) => Err(meta.error("this option is given twice")),
        None => Ok(()),
    }
}

/// Reads `key = ".."` into `option`, once.
pub(crate) fn set(meta: &ParseNestedMeta<'_>, option: &mut Option<LitStr>) -> syn::Result<()> {
    once(meta, option.as_ref())?;

    *option = Some(meta.value()?.parse()?);

    Ok(())
}
