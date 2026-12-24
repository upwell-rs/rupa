//! The types of columns: Rust types known by their name, types of the
//! database, and JSON.

use std::fmt::Display;
use std::str::FromStr;

use syn::ext::IdentExt as _;
use syn::parse::ParseStream;
use syn::parse::discouraged::Speculative as _;
use syn::{
    Expr, ExprLit, GenericArgument, Ident, Lit, LitStr, Path, PathArguments, Token, Type,
    TypeArray, TypePath,
};

use crate::attribute::option_inner;
use crate::name::{self, ObjectName};
use crate::step::TypeKind;

/// The type of a column or of a composite's field.
#[derive(Clone)]
#[non_exhaustive]
pub struct ColumnType {
    /// Whether it is an `Option`.
    pub nullable: bool,
    /// What is in it.
    pub written: Written,
}

/// How a column's type is written.
#[derive(Clone)]
#[non_exhaustive]
pub enum Written {
    /// A Rust type.
    #[non_exhaustive]
    Rust {
        /// The type as written, `Option` included.
        ty: Type,
        /// What its name says it is, without the `Option`.
        known: Known,
    },
    /// The type of a `#[column(json)]` column, without the `Option`.
    Json(Type),
    /// `type ".."`: a type the database has.
    Named(ObjectName),
    /// `set ".."`: a set of an enum the database has.
    Set(ObjectName),
}

/// What the last segment of a Rust type's path says it is.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum Known {
    /// `bool`.
    Bool,
    /// `i16`.
    I16,
    /// `i32`.
    I32,
    /// `i64`.
    I64,
    /// `f32`.
    F32,
    /// `f64`.
    F64,
    /// `String`.
    Text,
    /// `VarChar<N>`.
    VarChar(u32),
    /// `Vec<u8>` or `Bytes`.
    Bytes,
    /// `VarBinary<N>`.
    VarBinary(u32),
    /// `[u8; N]`.
    Binary(u32),
    /// `Decimal<P, S>`.
    #[non_exhaustive]
    Decimal {
        /// The digits in all.
        precision: u8,
        /// The digits after the point.
        scale: u8,
    },
    /// `Uuid`.
    Uuid,
    /// `NaiveDate`.
    Date,
    /// `NaiveTime`.
    Time,
    /// `NaiveDateTime`.
    Timestamp,
    /// `DateTime<Utc>`.
    TimestampTz,
    /// `Json<T>`.
    Json,
    /// `Vec<T>` of anything but `u8`.
    Array(Box<Known>),
    /// `EnumSet<E>` of an enum the migration created before.
    EnumSet(Ident),
    /// An enum or a struct the migration created before.
    Created(Ident),
}

/// The error for a number written as anything but a literal.
const NO_NUMBER: &str =
    "write the number itself: the build script reads this file without the constants of others";

/// The Rust types a migration has created so far.
pub(crate) type CreatedTypes = [(Ident, TypeKind)];

impl ColumnType {
    /// Reads a column's type, which may name one of `created`.
    pub(crate) fn parse(input: ParseStream<'_>, created: &CreatedTypes) -> syn::Result<Self> {
        if let Some(database) = Database::parse(input)? {
            return Ok(database.0);
        }

        let ty: Type = input.parse()?;
        let inner = option_inner(&ty);
        let known = Known::of(inner.unwrap_or(&ty), created)?;

        Ok(Self {
            nullable: inner.is_some(),
            written: Written::Rust { ty, known },
        })
    }

    /// Reads the type of a `#[column(json)]` column.
    pub(crate) fn json(input: ParseStream<'_>) -> syn::Result<Self> {
        let ty: Type = input.parse()?;
        let inner = option_inner(&ty).cloned();

        Ok(Self {
            nullable: inner.is_some(),
            written: Written::Json(inner.unwrap_or(ty)),
        })
    }
}

impl ColumnType {
    /// Whether its values are dates or times, as its name says.
    pub(crate) const fn is_date_or_time(&self) -> bool {
        matches!(
            self.written,
            Written::Rust {
                known: Known::Date | Known::Time | Known::Timestamp | Known::TimestampTz,
                ..
            }
        )
    }
}

/// A type of the database: `type ".."` or `set ".."`, or an `Option` of
/// either, which no Rust type is written like.
struct Database(ColumnType);

impl Database {
    /// The type of the database `input` starts with, if it does.
    fn parse(input: ParseStream<'_>) -> syn::Result<Option<Self>> {
        if let Some(written) = Self::bare(input)? {
            return Ok(Some(Self(ColumnType {
                nullable: false,
                written,
            })));
        }

        let ahead = input.fork();

        if !ahead.peek(Ident) || ahead.parse::<Ident>()? != "Option" || !ahead.peek(Token![<]) {
            return Ok(None);
        }

        ahead.parse::<Token![<]>()?;

        let Some(written) = Self::bare(&ahead)? else {
            return Ok(None);
        };

        ahead.parse::<Token![>]>()?;
        input.advance_to(&ahead);

        Ok(Some(Self(ColumnType {
            nullable: true,
            written,
        })))
    }

    fn bare(input: ParseStream<'_>) -> syn::Result<Option<Written>> {
        if input.peek(Token![type]) {
            input.parse::<Token![type]>()?;

            return name::object(input).map(|name| Some(Written::Named(name)));
        }

        if !input.peek(Ident) || !input.peek2(LitStr) {
            return Ok(None);
        }

        let word: Ident = input.parse()?;

        if word != "set" {
            return Err(syn::Error::new(
                word.span(),
                "expected a Rust type, `type \"..\"` or `set \"..\"`",
            ));
        }

        name::object(input).map(|name| Some(Written::Set(name)))
    }
}

impl Known {
    /// What `ty`, which is no `Option`, is by its name.
    fn of(ty: &Type, created: &CreatedTypes) -> syn::Result<Self> {
        match ty {
            Type::Array(array) => Self::array(array),
            Type::Path(path) if path.qself.is_none() => Self::path(ty, path, created),
            _ => Err(unknown(ty)),
        }
    }

    fn array(array: &TypeArray) -> syn::Result<Self> {
        let length = literal_number(&array.len)?;

        match is_byte(&array.elem) {
            true => Ok(Self::Binary(length)),
            false => Err(syn::Error::new_spanned(
                array,
                "an array of a fixed length holds bytes, as `[u8; 16]`; a PostgreSQL array is a \
                 `Vec<T>`",
            )),
        }
    }

    fn path(ty: &Type, path: &TypePath, created: &CreatedTypes) -> syn::Result<Self> {
        let Some(last) = path.path.segments.last() else {
            return Err(unknown(ty));
        };
        let name = last.ident.unraw().to_string();
        let arguments: Vec<&GenericArgument> = match &last.arguments {
            PathArguments::None => Vec::new(),
            PathArguments::AngleBracketed(arguments) => arguments.args.iter().collect(),
            PathArguments::Parenthesized(_) => return Err(unknown(ty)),
        };

        if arguments.is_empty()
            && let Some((ident, _)) = created.iter().find(|(ident, _)| *ident == last.ident)
        {
            return Ok(Self::Created(ident.clone()));
        }

        Ok(match (name.as_str(), arguments.as_slice()) {
            ("bool", []) => Self::Bool,
            ("i16", []) => Self::I16,
            ("i32", []) => Self::I32,
            ("i64", []) => Self::I64,
            ("f32", []) => Self::F32,
            ("f64", []) => Self::F64,
            ("String", []) => Self::Text,
            ("Bytes", []) => Self::Bytes,
            ("Uuid", []) => Self::Uuid,
            ("NaiveDate", []) => Self::Date,
            ("NaiveTime", []) => Self::Time,
            ("NaiveDateTime", []) => Self::Timestamp,
            ("DateTime", [GenericArgument::Type(zone)]) if is(zone, "Utc") => Self::TimestampTz,
            ("VarChar", [length]) => Self::VarChar(number(length)?),
            ("VarBinary", [length]) => Self::VarBinary(number(length)?),
            ("Decimal", [precision, scale]) => Self::Decimal {
                precision: number(precision)?,
                scale: number(scale)?,
            },
            ("Json", [_]) => Self::Json,
            ("Vec", [GenericArgument::Type(element)]) if is_byte(element) => Self::Bytes,
            ("Vec", [GenericArgument::Type(element)]) => Self::Array(Box::new(Self::of(
                option_inner(element).unwrap_or(element),
                created,
            )?)),
            ("EnumSet", [GenericArgument::Type(of)]) => Self::set(of, created)?,
            _ => return Err(unknown(ty)),
        })
    }

    /// An `EnumSet` of `of`, which the migration must have created.
    fn set(of: &Type, created: &CreatedTypes) -> syn::Result<Self> {
        created
            .iter()
            .find(|(ident, kind)| *kind == TypeKind::Enum && is(of, &ident.to_string()))
            .map(|(ident, _)| Self::EnumSet(ident.clone()))
            .ok_or_else(|| {
                syn::Error::new_spanned(
                    of,
                    "no enum this migration created before; a set of an enum an earlier migration \
                     created is `set \"its_name\"`",
                )
            })
    }
}

/// Whether the last segment of `ty` is `name`, without arguments.
fn is(ty: &Type, name: &str) -> bool {
    matches!(
        ty,
        Type::Path(TypePath { qself: None, path: Path { segments, .. } })
            if segments.last().is_some_and(|last| last.ident == name && last.arguments.is_none())
    )
}

fn is_byte(ty: &Type) -> bool {
    is(ty, "u8")
}

/// The number a const argument is written as.
fn number<N>(argument: &GenericArgument) -> syn::Result<N>
where
    N: FromStr,
    N::Err: Display,
{
    match argument {
        GenericArgument::Const(expr) => literal_number(expr),
        other => Err(syn::Error::new_spanned(other, NO_NUMBER)),
    }
}

/// The number `expr` is written as, which must be an integer literal.
pub(crate) fn literal_number<N>(expr: &Expr) -> syn::Result<N>
where
    N: FromStr,
    N::Err: Display,
{
    match expr {
        Expr::Lit(ExprLit {
            lit: Lit::Int(number),
            ..
        }) => number.base10_parse(),
        other => Err(syn::Error::new_spanned(other, NO_NUMBER)),
    }
}

/// The error for a type no column is known to have.
fn unknown(ty: &Type) -> syn::Error {
    let name = match ty {
        Type::Path(path) => path.path.segments.last().map(|last| &last.ident),
        _ => None,
    };
    let known = match name {
        Some(name) => format!("no column type is known by the name `{name}`"),
        None => "this is no column type".to_owned(),
    };

    syn::Error::new_spanned(
        ty,
        format!(
            "{known}; expected `bool`, `i16`, `i32`, `i64`, \
             `f32`, `f64`, `String`, `VarChar<N>`, `Vec<u8>`, `Bytes`, `VarBinary<N>`, `[u8; N]`, \
             `Decimal<P, S>`, `Uuid`, `NaiveDate`, `NaiveTime`, `NaiveDateTime`, \
             `DateTime<Utc>`, `Json<T>`, a `Vec` of one of them, a type this migration created \
             before, or a type of the database as `type \"its_name\"`"
        ),
    )
}
