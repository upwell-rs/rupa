//! A list of fields in an attribute: `field` or `(a, b, ..)`.

use std::collections::BTreeSet;

use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{Ident, Token, token};

/// The most fields `on = (..)` or `update = (..)` takes: the largest tuple
/// of column handles the upsert builder accepts.
const MAX_FIELDS: usize = 8;

/// `field` or `(a, b, ..)`: one to [`MAX_FIELDS`] distinct fields.
pub(crate) fn parse_fields(input: ParseStream) -> syn::Result<Vec<Ident>> {
    if !input.peek(token::Paren) {
        return Ok(vec![input.parse()?]);
    }

    let content;
    let paren = syn::parenthesized!(content in input);
    let fields = Punctuated::<Ident, Token![,]>::parse_terminated(&content)?;
    if fields.is_empty() {
        return Err(syn::Error::new(
            paren.span.join(),
            "expected at least one field",
        ));
    }

    let mut seen = BTreeSet::new();
    for (n, field) in fields.iter().enumerate() {
        if n == MAX_FIELDS {
            return Err(syn::Error::new(
                field.span(),
                format!("at most {MAX_FIELDS} fields"),
            ));
        }

        if !seen.insert(field) {
            return Err(syn::Error::new(
                field.span(),
                format!("`{field}` given twice"),
            ));
        }
    }

    Ok(fields.into_iter().collect())
}
