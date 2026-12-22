//! Rust written in options, parsed before it is written into generated
//! source.
//!
//! What parses is written as given, unless it holds a comment: then its
//! tokens are written instead, so nothing but the parsed tokens can reach
//! the generated file.

use proc_macro2::TokenStream;
use syn::parse::Parser;
use syn::{Attribute, Ident, Path, Type};

use super::{Expected, SchemaError};

/// Attributes rupa writes itself, which an option can't add.
const RESERVED: [&str; 4] = ["entity", "id", "column", "rupa"];

/// A type, written as `option` gave it.
pub(super) fn rust_type(option: &str, text: &str) -> Result<String, SchemaError> {
    let tokens = tokens(option, text, Expected::Type)?;

    syn::parse2::<Type>(tokens.clone())
        .map_err(|source| invalid(option, text, Expected::Type, source))?;

    Ok(written(text, &tokens))
}

/// A derive's path, and its last segment, by which derives given twice are
/// found.
pub(super) fn derive(option: &str, text: &str) -> Result<(String, String), SchemaError> {
    let tokens = tokens(option, text, Expected::Derive)?;
    let path = Path::parse_mod_style
        .parse2(tokens.clone())
        .map_err(|source| invalid(option, text, Expected::Derive, source))?;
    let last = path
        .segments
        .last()
        .map(|segment| segment.ident.to_string())
        .unwrap_or_default();

    Ok((written(text, &tokens), last))
}

/// One or more outer attributes, none of them rupa's own.
pub(super) fn attributes(option: &str, text: &str) -> Result<String, SchemaError> {
    let tokens = tokens(option, text, Expected::Attribute)?;
    let parsed = Attribute::parse_outer
        .parse2(tokens.clone())
        .map_err(|source| invalid(option, text, Expected::Attribute, source))?;

    if parsed.is_empty() {
        return Err(invalid(
            option,
            text,
            Expected::Attribute,
            syn::Error::new(proc_macro2::Span::call_site(), "no attribute"),
        ));
    }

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

    Ok(written(text, &tokens))
}

/// A name of the options' for a type or field.
pub(super) fn identifier(option: &str, text: &str) -> Result<String, SchemaError> {
    syn::parse_str::<Ident>(text)
        .map(|_| text.to_owned())
        .map_err(|source| invalid(option, text, Expected::Identifier, source))
}

fn tokens(option: &str, text: &str, expected: Expected) -> Result<TokenStream, SchemaError> {
    text.parse::<TokenStream>()
        .map_err(|error| invalid(option, text, expected, syn::Error::from(error)))
}

fn written(text: &str, tokens: &TokenStream) -> String {
    if text.contains("//") || text.contains("/*") {
        tokens.to_string()
    } else {
        text.trim().to_owned()
    }
}

fn invalid(option: &str, text: &str, expected: Expected, source: syn::Error) -> SchemaError {
    SchemaError::Option {
        option: option.to_owned(),
        text: text.to_owned(),
        expected,
        source,
    }
}
