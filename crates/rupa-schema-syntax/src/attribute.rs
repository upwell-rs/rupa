//! What `schema_change!` shares with rupa's derives and `table!`, and the
//! text of an attribute.

use proc_macro2::{Delimiter, Spacing, TokenStream, TokenTree};
use syn::meta::ParseNestedMeta;
use syn::{Attribute, GenericArgument, LitStr, Meta, Path, PathArguments, Type};

/// `#[id]`: a column of the primary key.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct Key {
    /// `#[id(generated)]`: the database numbers the rows.
    pub generated: bool,
}

/// An option of `#[column(..)]` that means the same wherever a column is
/// declared.
#[non_exhaustive]
pub enum ColumnOption {
    /// `name = ".."`: the column's name in the database.
    Name(LitStr),
    /// `json`: the value is stored as JSON.
    Json,
}

impl Key {
    /// Reads `#[id]` or `#[id(generated)]`.
    pub fn parse(attribute: &Attribute) -> syn::Result<Self> {
        let mut generated = false;

        if !matches!(attribute.meta, Meta::Path(_)) {
            attribute.parse_nested_meta(|meta| {
                if !meta.path.is_ident("generated") {
                    return Err(meta.error("unknown `id` option; expected `generated`"));
                }

                generated = true;

                Ok(())
            })?;
        }

        Ok(Self { generated })
    }
}

impl ColumnOption {
    /// The option at `meta`; `None` for one that is not shared, which the
    /// caller reads or refuses.
    pub fn parse(meta: &ParseNestedMeta<'_>) -> syn::Result<Option<Self>> {
        if meta.path.is_ident("name") {
            return Ok(Some(Self::Name(meta.value()?.parse()?)));
        }

        Ok(meta.path.is_ident("json").then_some(Self::Json))
    }
}

/// Reads one `#[rupa(crate = path)]` attribute into `path`.
pub fn crate_path(attribute: &Attribute, path: &mut Option<Path>) -> syn::Result<()> {
    attribute.parse_nested_meta(|meta| {
        if !meta.path.is_ident("crate") {
            return Err(meta.error("unknown `rupa` attribute; expected `crate = path`"));
        }

        if path.is_some() {
            return Err(meta.error("this option is given twice"));
        }

        *path = Some(meta.value()?.parse()?);

        Ok(())
    })
}

/// `Some(U)` if `ty` is syntactically `Option<U>`.
pub fn option_inner(ty: &Type) -> Option<&Type> {
    only_argument(ty, "Option")
}

/// `Some(U)` if `ty` is syntactically `Vec<U>`.
pub fn vec_inner(ty: &Type) -> Option<&Type> {
    only_argument(ty, "Vec")
}

/// The one type argument of `ty`, if its last segment is `name`.
fn only_argument<'ty>(ty: &'ty Type, name: &str) -> Option<&'ty Type> {
    let Type::Path(path) = ty else { return None };
    let last = path.path.segments.last()?;
    let PathArguments::AngleBracketed(arguments) = &last.arguments else {
        return None;
    };

    if path.qself.is_some() || last.ident != name {
        return None;
    }

    match arguments.args.first()? {
        GenericArgument::Type(inner) if arguments.args.len() == 1 => Some(inner),
        _ => None,
    }
}

/// `tokens` as one line of source, the same from a macro and from a parsed
/// file: `#[serde(rename_all = "camelCase")]`.
pub fn text(tokens: TokenStream) -> String {
    let mut out = String::new();
    let mut before = Before::Nothing;

    for token in tokens {
        if before.spaced(&token) {
            out.push(' ');
        }

        before = Before::of(&token);

        match token {
            TokenTree::Group(group) => {
                let (open, close) = match group.delimiter() {
                    Delimiter::Parenthesis => ("(", ")"),
                    Delimiter::Bracket => ("[", "]"),
                    Delimiter::Brace => ("{ ", " }"),
                    Delimiter::None => ("", ""),
                };

                out.push_str(open);
                out.push_str(&text(group.stream()));
                out.push_str(close);
            }
            other => out.push_str(&other.to_string()),
        }
    }

    out
}

/// What the next token is written after.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Before {
    /// Nothing, or punctuation the next token belongs to: `#`, `!`, the
    /// first `:` of `::`.
    Nothing,
    /// The second `:` of a path separator.
    Separator,
    /// A word a list of arguments may follow.
    Word,
    /// Anything else.
    Other,
}

impl Before {
    fn of(token: &TokenTree) -> Self {
        match token {
            TokenTree::Ident(_) => Self::Word,
            TokenTree::Punct(punct) if punct.spacing() == Spacing::Joint => Self::Nothing,
            TokenTree::Punct(punct) => match punct.as_char() {
                '#' | '!' | '&' => Self::Nothing,
                ':' => Self::Separator,
                _ => Self::Other,
            },
            TokenTree::Group(_) | TokenTree::Literal(_) => Self::Other,
        }
    }

    /// Whether a space goes before `token`.
    fn spaced(self, token: &TokenTree) -> bool {
        match (self, token) {
            (Self::Nothing | Self::Separator, _) => false,
            (Self::Word, TokenTree::Group(group)) => group.delimiter() == Delimiter::Brace,
            (Self::Word, TokenTree::Punct(punct)) => {
                !matches!(punct.as_char(), ',' | ':' | '!' | ';')
            }
            (_, TokenTree::Punct(punct)) => !matches!(punct.as_char(), ',' | ';'),
            _ => true,
        }
    }
}
