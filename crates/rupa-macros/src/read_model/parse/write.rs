//! The write options of `#[model(..)]`, and `#[id]` on a field.

use proc_macro2::Span;
use syn::parse::ParseStream;
use syn::spanned::Spanned;
use syn::{Attribute, Ident, Meta, Token, token};

use super::FieldKind;

/// One write option of `#[model(..)]`.
#[derive(Debug, PartialEq, Eq)]
pub(in crate::read_model) enum WriteOption {
    /// `insert`, or `insert(parent = column)` for a model that is only
    /// inserted under a parent, which supplies the column.
    Insert { parent: Option<Ident> },
    /// `update`.
    Update,
}

impl WriteOption {
    /// The keyword that gives the option.
    fn keyword(&self) -> &'static str {
        match self {
            Self::Insert { .. } => "insert",
            Self::Update => "update",
        }
    }
}

/// The write options a model gives, each with the span of its keyword.
#[derive(Debug, Default)]
pub(in crate::read_model) struct WriteOptions(Vec<(WriteOption, Span)>);

impl WriteOptions {
    /// Records the option `key` starts, reading the rest of it from
    /// `input`; `false` if `key` is no write option, which leaves it to the
    /// caller. An option is given at most once.
    pub(super) fn parse(&mut self, key: &Ident, input: ParseStream) -> syn::Result<bool> {
        let option = if key == "insert" {
            WriteOption::Insert {
                parent: parent(input)?,
            }
        } else if key == "update" {
            WriteOption::Update
        } else {
            return Ok(false);
        };
        let keyword = option.keyword();

        if self.0.iter().any(|(given, _)| given.keyword() == keyword) {
            return Err(syn::Error::new(
                key.span(),
                format!("`{keyword}` given twice"),
            ));
        }

        if !input.is_empty() && !input.peek(Token![,]) {
            return Err(input.error(match option {
                WriteOption::Insert { .. } => {
                    "`insert` takes no value; a column the parent supplies is \
                     `insert(parent = column)`"
                }
                WriteOption::Update => "`update` is a flag and takes no value",
            }));
        }

        self.0.push((option, key.span()));

        Ok(true)
    }
}

/// The `(parent = column)` that may follow `insert`.
fn parent(input: ParseStream) -> syn::Result<Option<Ident>> {
    if !input.peek(token::Paren) {
        return Ok(None);
    }

    let content;
    let paren = syn::parenthesized!(content in input);
    let mut parent = None;

    while !content.is_empty() {
        let key: Ident = content.parse()?;

        if key != "parent" {
            return Err(syn::Error::new(key.span(), "expected `parent = column`"));
        }

        if parent.is_some() {
            return Err(syn::Error::new(key.span(), "`parent` given twice"));
        }

        content.parse::<Token![=]>()?;

        parent = Some(content.parse()?);

        if !content.is_empty() {
            content.parse::<Token![,]>()?;
        }
    }

    if parent.is_none() {
        return Err(syn::Error::new(
            paren.span.join(),
            "name the column the parent supplies: `insert(parent = column)`",
        ));
    }

    Ok(parent)
}

/// The span of the field's `#[id]`, which marks a column of the base as part
/// of the key.
pub(super) fn id_attr(attrs: &[Attribute], kind: &FieldKind) -> syn::Result<Option<Span>> {
    let mut id = None;

    for attr in attrs.iter().filter(|a| a.path().is_ident("id")) {
        if !matches!(attr.meta, Meta::Path(_)) {
            return Err(syn::Error::new_spanned(
                &attr.meta,
                "`#[id]` takes no value on a model: the entity says which columns the database \
                 generates",
            ));
        }

        if id.is_some() {
            return Err(syn::Error::new_spanned(attr.path(), "`#[id]` given twice"));
        }

        if !matches!(kind, FieldKind::Base { .. }) {
            return Err(syn::Error::new_spanned(
                attr.path(),
                "`#[id]` marks a key column of the base: a plain field or `#[from(column)]`",
            ));
        }

        id = Some(attr.path().span());
    }

    Ok(id)
}

#[cfg(test)]
mod tests;
