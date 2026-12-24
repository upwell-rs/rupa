//! A column a migration creates or adds.

use syn::ext::IdentExt as _;
use syn::parse::{Parse, ParseStream};
use syn::punctuated::Punctuated;
use syn::{Attribute, Ident, LitStr, Token, parenthesized, token};

use crate::attribute::{ColumnOption, Key};
use crate::copied::{self, Split};
use crate::name::{self, ObjectName};
use crate::ty::{ColumnType, CreatedTypes};

/// A column to create.
#[non_exhaustive]
pub struct Column {
    /// The column's name in the database, at the tokens that give it.
    pub name: LitStr,
    /// Its type.
    pub ty: ColumnType,
    /// `#[id]`, if it is of the primary key.
    pub key: Option<Key>,
    /// `#[column(default = ..)]`: its default.
    pub default: Option<ColumnDefault>,
    /// `#[comment = ".."]`.
    pub comment: Option<LitStr>,
    /// `#[column(references = "t"."c")]`: its foreign key.
    pub references: Option<References>,
}

/// The default of a column.
#[non_exhaustive]
pub enum ColumnDefault {
    /// `".."`: SQL, as it is.
    Sql(LitStr),
    /// `now`: the time of the insert in UTC, at the word.
    Now(Ident),
    /// `verbatim("..")`: SQL that no database refuses.
    Verbatim(LitStr),
}

/// The column a foreign key references.
#[non_exhaustive]
pub struct References {
    /// Its table.
    pub table: ObjectName,
    /// Its name.
    pub column: LitStr,
    /// `on_delete = ..`, if it is given.
    pub on_delete: Option<OnDelete>,
}

/// What deleting a referenced row does.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum OnDelete {
    /// `no_action`.
    NoAction,
    /// `restrict`.
    Restrict,
    /// `cascade`.
    Cascade,
    /// `set_null`.
    SetNull,
}

/// The error for a default that is neither SQL nor the current time.
const NO_DEFAULT: &str =
    "expected `now`, SQL in quotes as `default = \"0\"`, or `verbatim(\"..\")`";

/// The error for `verbatim` without just its SQL.
const NO_VERBATIM: &str = "expected only SQL in quotes, as `verbatim(\"CURRENT_TIMESTAMP\")`";

/// The options of `#[column(..)]`.
#[derive(Default)]
struct Options {
    name: Option<LitStr>,
    json: bool,
    default: Option<ColumnDefault>,
    references: Option<References>,
    on_delete: Option<(Ident, OnDelete)>,
}

impl Column {
    /// Reads `name: type` with its `attributes`, and gives what they hold for
    /// generated code beside it.
    pub(crate) fn parse(
        input: ParseStream<'_>,
        attributes: Vec<Attribute>,
        created: &CreatedTypes,
    ) -> syn::Result<(Self, Split)> {
        let mut split = Split::of(attributes, &copied::COLUMN)?;
        let mut key = None;
        let mut options = Options::default();
        let ident: Ident = input.parse()?;

        for attribute in &split.own {
            if attribute.path().is_ident("id") {
                if key.is_some() {
                    return Err(syn::Error::new_spanned(attribute, "a second `#[id]`"));
                }

                key = Some(Key::parse(attribute)?);
            } else {
                options.read(attribute)?;
            }
        }

        input.parse::<Token![:]>()?;

        let ty = match options.json {
            true => ColumnType::json(input)?,
            false => ColumnType::parse(input, created)?,
        };

        if let Some(ColumnDefault::Now(now)) = &options.default
            && !ty.is_date_or_time()
        {
            return Err(syn::Error::new(
                now.span(),
                "only a `NaiveDate`, `NaiveTime`, `NaiveDateTime` or `DateTime<Utc>` column can \
                 default to `now`",
            ));
        }

        let comment = split.comment.take();
        let column = Self {
            name: options.name.take().unwrap_or_else(|| name::of(&ident)),
            ty,
            key,
            default: options.default.take(),
            comment,
            references: options.references()?,
        };

        Ok((column, split))
    }
}

impl Options {
    fn read(&mut self, attribute: &Attribute) -> syn::Result<()> {
        attribute.parse_nested_meta(|meta| {
            if meta.path.is_ident("name") {
                name::once(&meta, self.name.as_ref())?;
            }

            match ColumnOption::parse(&meta)? {
                Some(ColumnOption::Name(name)) => {
                    name::refuse_empty(&name)?;
                    self.name = Some(name);

                    return Ok(());
                }
                Some(ColumnOption::Json) => {
                    self.json = true;

                    return Ok(());
                }
                None => {}
            }

            if meta.path.is_ident("default") {
                name::once(&meta, self.default.as_ref())?;
                self.default = Some(meta.value()?.parse()?);

                Ok(())
            } else if meta.path.is_ident("references") {
                name::once(&meta, self.references.as_ref())?;
                self.references = Some(References::parse(meta.value()?)?);

                Ok(())
            } else if meta.path.is_ident("on_delete") {
                name::once(&meta, self.on_delete.as_ref())?;

                let action: Ident = meta.value()?.parse()?;
                let known = OnDelete::of(&action)?;

                self.on_delete = Some((action, known));

                Ok(())
            } else {
                Err(meta.error(
                    "unknown `column` option; expected `name = \"..\"`, `json`, \
                     `default = \"..\"`, `default = now`, \
                     `references = \"table\".\"column\"` or `on_delete = ..`",
                ))
            }
        })
    }

    fn references(self) -> syn::Result<Option<References>> {
        match (self.references, self.on_delete) {
            (Some(references), on_delete) => Ok(Some(References {
                on_delete: on_delete.map(|(_, action)| action),
                ..references
            })),
            (None, Some((at, _))) => Err(syn::Error::new(
                at.span(),
                "`on_delete` is about a foreign key; add `references = \"table\".\"column\"`",
            )),
            (None, None) => Ok(None),
        }
    }
}

impl Parse for ColumnDefault {
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        if input.peek(LitStr) {
            return input.parse().map(Self::Sql);
        }

        if input.peek(Ident::peek_any) {
            let word = Ident::parse_any(input)?;

            if word == "now" {
                return Ok(Self::Now(word));
            }

            if word == "verbatim" {
                return Self::verbatim(&word, input);
            }

            return Err(syn::Error::new(word.span(), NO_DEFAULT));
        }

        Err(input.error(NO_DEFAULT))
    }
}

impl ColumnDefault {
    /// Reads `("..")`, after the word `verbatim`.
    fn verbatim(word: &Ident, input: ParseStream<'_>) -> syn::Result<Self> {
        if !input.peek(token::Paren) {
            return Err(syn::Error::new(word.span(), NO_VERBATIM));
        }

        let content;

        parenthesized!(content in input);

        if !content.peek(LitStr) {
            return Err(content.error(NO_VERBATIM));
        }

        let sql = content.parse()?;

        if !content.is_empty() {
            return Err(content.error(NO_VERBATIM));
        }

        Ok(Self::Verbatim(sql))
    }
}

impl References {
    /// Reads `"table"."column"` or `"schema"."table"."column"`.
    fn parse(input: ParseStream<'_>) -> syn::Result<Self> {
        let parts = Punctuated::<LitStr, Token![.]>::parse_separated_nonempty(input)?;
        let mut parts = parts.into_iter();
        let (table, column) = match (parts.next(), parts.next(), parts.next(), parts.next()) {
            (Some(table), Some(column), None, _) => (ObjectName::new(None, table), column),
            (Some(schema), Some(table), Some(column), None) => {
                (ObjectName::new(Some(schema), table), column)
            }
            (Some(first), ..) => {
                return Err(syn::Error::new(
                    first.span(),
                    "a foreign key references `\"table\".\"column\"` or \
                     `\"schema\".\"table\".\"column\"`",
                ));
            }
            (None, ..) => return Err(input.error("expected `\"table\".\"column\"`")),
        };

        name::refuse_empty(&column)?;

        Ok(Self {
            table: table.filled()?,
            column,
            on_delete: None,
        })
    }
}

impl OnDelete {
    fn of(action: &Ident) -> syn::Result<Self> {
        Ok(match action.to_string().as_str() {
            "no_action" => Self::NoAction,
            "restrict" => Self::Restrict,
            "cascade" => Self::Cascade,
            "set_null" => Self::SetNull,
            _ => {
                return Err(syn::Error::new(
                    action.span(),
                    "expected `cascade`, `restrict`, `set_null` or `no_action`",
                ));
            }
        })
    }
}
