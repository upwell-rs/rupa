//! Rust written in options, parsed before it is written into generated
//! source.
//!
//! What parses is written as given, unless it holds a comment: then its
//! tokens are written instead, so nothing but the parsed tokens can reach
//! the generated file.

use proc_macro2::TokenStream;
use syn::parse::Parser;
use syn::punctuated::Punctuated;
use syn::{Attribute, Ident, Path, Token, Type, parse_quote};

use super::{Capabilities, Expected, OptionScope, SchemaError};

/// Attributes rupa writes itself, which an option can't add.
const RESERVED: [&str; 4] = ["entity", "id", "column", "rupa"];

/// Where an option's text is given: the option, such as
/// `TableOptions::name`, and what it is set for.
#[derive(Debug, Clone, Copy)]
pub(super) struct Site<'a> {
    pub(super) option: &'static str,
    pub(super) scope: Scope<'a>,
}

/// What an option is set for, borrowed until an error owns it.
#[derive(Debug, Clone, Copy)]
pub(super) enum Scope<'a> {
    Schema,
    DatabaseType(&'a str),
    Table(&'a str),
    Type(&'a str),
    Column { table: &'a str, column: &'a str },
}

impl<'a> Site<'a> {
    /// `option` of [`SchemaOptions`](super::SchemaOptions), for every table.
    pub(super) const fn schema(option: &'static str) -> Self {
        Self {
            option,
            scope: Scope::Schema,
        }
    }

    /// `option` for the database type `declared`.
    pub(super) const fn database_type(option: &'static str, declared: &'a str) -> Self {
        Self {
            option,
            scope: Scope::DatabaseType(declared),
        }
    }

    /// `option` of the table `table`.
    pub(super) const fn table(option: &'static str, table: &'a str) -> Self {
        Self {
            option,
            scope: Scope::Table(table),
        }
    }

    /// `option` of the enum or composite type `name`.
    pub(super) const fn named_type(option: &'static str, name: &'a str) -> Self {
        Self {
            option,
            scope: Scope::Type(name),
        }
    }

    /// `option` of the column `column` of `table`.
    pub(super) const fn column(option: &'static str, table: &'a str, column: &'a str) -> Self {
        Self {
            option,
            scope: Scope::Column { table, column },
        }
    }
}

impl Scope<'_> {
    fn owned(self) -> OptionScope {
        match self {
            Self::Schema => OptionScope::Schema,
            Self::DatabaseType(declared) => OptionScope::DatabaseType(declared.to_owned()),
            Self::Table(table) => OptionScope::Table(table.to_owned()),
            Self::Type(name) => OptionScope::Type(name.to_owned()),
            Self::Column { table, column } => OptionScope::Column {
                table: table.to_owned(),
                column: column.to_owned(),
            },
        }
    }
}

/// A derive an option gives.
#[derive(Debug, Clone)]
pub(super) struct Derive {
    /// The text to write.
    pub(super) written: String,
    /// The path's segments joined by `::`, without a leading `::`, by which
    /// a derive given twice is found.
    pub(super) path: String,
    /// The last segment, the name the derive is used by.
    pub(super) name: String,
}

/// An attribute a migration gives a table or type, by what is made of it.
#[derive(Debug, Clone)]
pub(super) enum Given {
    /// The derives of a `#[derive(..)]`.
    Derives(Vec<Derive>),
    /// The capabilities of an `#[entity(..)]`.
    Capabilities(Capabilities),
    /// Any other, written as it is.
    Other(String),
}

/// A type, written as `site` gave it.
pub(super) fn rust_type(site: Site<'_>, text: &str) -> Result<String, SchemaError> {
    let tokens = tokens(site, text, Expected::Type)?;

    syn::parse2::<Type>(tokens.clone())
        .map_err(|source| invalid(site, text, Expected::Type, source))?;

    Ok(written(text, &tokens))
}

/// A derive's path.
pub(super) fn derive(site: Site<'_>, text: &str) -> Result<Derive, SchemaError> {
    let tokens = tokens(site, text, Expected::Derive)?;
    let path = Path::parse_mod_style
        .parse2(tokens.clone())
        .map_err(|source| invalid(site, text, Expected::Derive, source))?;
    let mut segments: Vec<String> = path
        .segments
        .iter()
        .map(|segment| segment.ident.to_string())
        .collect();
    let joined = segments.join("::");

    Ok(Derive {
        written: written(text, &tokens),
        path: joined,
        name: segments.pop().unwrap_or_default(),
    })
}

/// One or more outer attributes, none of them rupa's own.
pub(super) fn attributes(site: Site<'_>, text: &str) -> Result<String, SchemaError> {
    let tokens = tokens(site, text, Expected::Attribute)?;
    let written = written(text, &tokens);
    let parsed = outer(site, text, tokens)?;

    if let Some(reserved) = parsed
        .iter()
        .find(|attribute| RESERVED.iter().any(|name| attribute.path().is_ident(name)))
    {
        let name = reserved
            .path()
            .get_ident()
            .map(Ident::to_string)
            .unwrap_or_default();

        return Err(SchemaError::ReservedAttribute(name));
    }

    Ok(written)
}

/// The attributes `said`, then those the options give in `given` at `site`,
/// each read as [`attributes`] reads it.
pub(super) fn joined(
    said: impl IntoIterator<Item = String>,
    site: Site<'_>,
    given: &[String],
) -> Result<Vec<String>, SchemaError> {
    said.into_iter()
        .map(Ok)
        .chain(given.iter().map(|attribute| attributes(site, attribute)))
        .collect()
}

/// The outer attributes of `text`, those of a table or type, each by what
/// is made of it.
pub(super) fn given(site: Site<'_>, text: &str) -> Result<Vec<Given>, SchemaError> {
    let tokens = tokens(site, text, Expected::Attribute)?;

    outer(site, text, tokens)?
        .iter()
        .map(|attribute| one(site, text, attribute))
        .collect()
}

fn one(site: Site<'_>, text: &str, attribute: &Attribute) -> Result<Given, SchemaError> {
    let refused = |source| invalid(site, text, Expected::Attribute, source);

    if attribute.path().is_ident("derive") {
        let paths = attribute
            .parse_args_with(Punctuated::<Path, Token![,]>::parse_terminated)
            .map_err(refused)?;

        return paths
            .iter()
            .map(|path| derive(site, &rupa_schema_syntax::text(parse_quote!(#path))))
            .collect::<Result<_, _>>()
            .map(Given::Derives);
    }

    if attribute.path().is_ident("entity") {
        return rupa_schema_syntax::capabilities(attribute)
            .map(|named| Given::Capabilities(Capabilities::of_named(&named)))
            .map_err(refused);
    }

    let source = rupa_schema_syntax::text(parse_quote!(#attribute));

    attributes(site, &source).map(Given::Other)
}

/// The outer attributes that `tokens`, those of `text`, are: at least one.
fn outer(site: Site<'_>, text: &str, tokens: TokenStream) -> Result<Vec<Attribute>, SchemaError> {
    let refused = |source| invalid(site, text, Expected::Attribute, source);
    let parsed = Attribute::parse_outer.parse2(tokens).map_err(refused)?;

    if parsed.is_empty() {
        let none = syn::Error::new(proc_macro2::Span::call_site(), "no attribute");

        return Err(refused(none));
    }

    Ok(parsed)
}

/// A name of the options' for a type or field.
pub(super) fn identifier(site: Site<'_>, text: &str) -> Result<String, SchemaError> {
    syn::parse_str::<Ident>(text)
        .map(|_| text.to_owned())
        .map_err(|source| invalid(site, text, Expected::Identifier, source))
}

fn tokens(site: Site<'_>, text: &str, expected: Expected) -> Result<TokenStream, SchemaError> {
    text.parse::<TokenStream>()
        .map_err(|error| invalid(site, text, expected, syn::Error::from(error)))
}

fn written(text: &str, tokens: &TokenStream) -> String {
    if text.contains("//") || text.contains("/*") {
        tokens.to_string()
    } else {
        text.trim().to_owned()
    }
}

fn invalid(site: Site<'_>, text: &str, expected: Expected, source: syn::Error) -> SchemaError {
    SchemaError::Option {
        option: site.option,
        scope: site.scope.owned(),
        text: text.to_owned(),
        expected,
        source,
    }
}
