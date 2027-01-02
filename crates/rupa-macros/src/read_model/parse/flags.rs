//! The write options of a joined or `#[loaded]` field.

use proc_macro2::Span;
use syn::parse::ParseStream;
use syn::{Ident, Token};

/// What a joined or `#[loaded]` field writes of its rows: each option given,
/// with its span.
#[derive(Debug, Default)]
pub(in crate::read_model) struct FieldWrites {
    pub(in crate::read_model) insert: Option<Span>,
    pub(in crate::read_model) update: Option<Span>,
    pub(in crate::read_model) delete: Option<Span>,
}

impl FieldWrites {
    /// The span of the first option given, if the field's rows are written
    /// at all.
    pub(in crate::read_model) fn span(&self) -> Option<Span> {
        self.insert.or(self.update).or(self.delete)
    }

    /// Records the option `key` is, if it is a write option; `false` leaves
    /// it to the caller.
    pub(super) fn parse(&mut self, key: &Ident, input: ParseStream) -> syn::Result<bool> {
        let option = match key.to_string().as_str() {
            "insert" => &mut self.insert,
            "update" => &mut self.update,
            "delete" => &mut self.delete,
            _ => return Ok(false),
        };

        if option.replace(key.span()).is_some() {
            return Err(twice(key));
        }

        if !input.is_empty() && !input.peek(Token![,]) {
            return Err(syn::Error::new(
                key.span(),
                format!("`{key}` is a flag and takes no value"),
            ));
        }

        Ok(true)
    }
}

/// The error of an argument given a second time.
pub(super) fn twice(key: &Ident) -> syn::Error {
    syn::Error::new(key.span(), format!("`{key}` given twice"))
}
