//! The types and columns an enum can be made for, and those an enum's
//! options name.

use std::borrow::Cow;
use std::ptr;

use rupa_migrate::{DatabaseColumnType, DatabaseSchema, DatabaseType, DatabaseTypeKind, Engine};

use super::super::declared::{Declared, DeclaredType, UnnamedBits};
use super::super::kept::Kept;
use super::super::overrides::Overrides;
use super::super::resolve::type_key;
use super::super::{EnumOptions, SchemaError};

/// What an enum can be made for.
#[derive(Debug, Clone, Copy)]
pub(super) enum Origin<'a> {
    /// A PostgreSQL enum type.
    Type(&'a DatabaseType),
    /// A column.
    Column,
    /// An enum the migrations declare that no column is left of.
    Declared,
}

/// A type or column an enum can be made for: how options name it, its
/// labels, and whether it is a `SET`.
pub(super) struct Candidate<'a> {
    pub(super) key: Cow<'a, str>,
    pub(super) labels: &'a [String],
    pub(super) set: bool,
    pub(super) origin: Origin<'a>,
    /// The enum the migrations declare for it, if they declare one.
    pub(super) declared: Option<&'a DeclaredType>,
    /// The bits of a set whose enum has no name, as the enum says them.
    pub(super) unnamed_bits: Option<&'a UnnamedBits>,
    /// A column whose Rust type the options set, which gets no enum.
    pub(super) overridden: bool,
}

impl Candidate<'_> {
    /// Whether it is a column.
    pub(super) const fn is_column(&self) -> bool {
        matches!(self.origin, Origin::Column)
    }

    /// Whether the migrations declare one enum for both.
    pub(super) fn is_declared_as(&self, other: &Self) -> bool {
        match (self.declared, other.declared) {
            (Some(own), Some(other)) => ptr::eq(own, other),
            _ => false,
        }
    }
}

/// The PostgreSQL enum types of `schema`, then the `ENUM` and `SET` columns
/// of the tables and columns `kept`, marked if `overrides` give them another
/// type, then the enums `declared` that no column is left of.
pub(super) fn candidates<'a>(
    schema: &'a DatabaseSchema,
    kept: &Kept<'a>,
    overrides: &Overrides<'_>,
    declared: &'a Declared,
) -> Vec<Candidate<'a>> {
    let types = schema.types.iter().filter_map(|ty| match &ty.kind {
        DatabaseTypeKind::Enum(labels) => Some(Candidate {
            key: type_key(ty),
            labels,
            set: false,
            origin: Origin::Type(ty),
            declared: declared.of_type(&type_key(ty)),
            unnamed_bits: None,
            overridden: false,
        }),
        _ => None,
    });
    let columns = kept.columns().filter_map(|kept| {
        let (labels, set) = match &kept.column.ty {
            DatabaseColumnType::Enum(labels) => (labels, false),
            DatabaseColumnType::Set(labels) => (labels, true),
            _ => return None,
        };
        let key = format!("{}.{}", kept.label, kept.column.name);

        Some(Candidate {
            declared: declared.of_column(&key),
            unnamed_bits: declared.unnamed_bits(&key),
            key: Cow::Owned(key),
            labels,
            set,
            origin: Origin::Column,
            overridden: overrides.of(kept.given, &kept.column.declared).is_some(),
        })
    });
    let mut candidates: Vec<Candidate<'a>> = types.chain(columns).collect();

    if schema.engine != Engine::Postgres {
        let unused: Vec<Candidate<'a>> = declared
            .types()
            .filter(|ty| {
                !candidates.iter().any(|candidate| {
                    !candidate.overridden && candidate.declared.is_some_and(|own| ptr::eq(own, *ty))
                })
            })
            .map(|ty| Candidate {
                key: Cow::Borrowed(ty.key.as_str()),
                labels: &ty.labels,
                set: false,
                origin: Origin::Declared,
                declared: Some(ty),
                unnamed_bits: None,
                overridden: false,
            })
            .collect();

        candidates.extend(unused);
    }

    candidates
}

/// The candidates the options of the enum `name` give it, once they are
/// found to name only enums, one type on PostgreSQL, and no column whose
/// type the options set.
pub(super) fn members(
    schema: &DatabaseSchema,
    kept: &Kept<'_>,
    candidates: &[Candidate<'_>],
    name: &str,
    options: &EnumOptions,
) -> Result<Vec<usize>, SchemaError> {
    let mut members: Vec<usize> = Vec::new();

    if options.of.is_empty() {
        return Err(SchemaError::NoColumns(name.to_owned()));
    }

    for of in &options.of {
        match candidates
            .iter()
            .position(|candidate| candidate.key == of.as_str())
        {
            Some(member) if candidates[member].overridden => {
                return Err(SchemaError::OverriddenColumn {
                    enumeration: name.to_owned(),
                    of: of.clone(),
                });
            }
            Some(member) if !members.contains(&member) => members.push(member),
            Some(_) => {}
            None => return Err(missing(schema, kept, name, of)),
        }
    }

    let mut types = members
        .iter()
        .filter(|&&member| !candidates[member].is_column());

    if schema.engine == Engine::Postgres
        && let (Some(first), Some(second)) = (types.next(), types.next())
    {
        return Err(SchemaError::SeveralTypes {
            enumeration: name.to_owned(),
            first: candidates[*first].key.to_string(),
            second: candidates[*second].key.to_string(),
        });
    }

    Ok(members)
}

/// Why `of`, given the enum `name`, is no enum the schema has.
fn missing(schema: &DatabaseSchema, kept: &Kept<'_>, name: &str, of: &str) -> SchemaError {
    let not_an_enum = || SchemaError::NotAnEnum {
        enumeration: name.to_owned(),
        of: of.to_owned(),
    };

    if schema.engine == Engine::Postgres {
        return match schema.types.iter().any(|ty| type_key(ty) == of) {
            true => not_an_enum(),
            false => SchemaError::UnknownType(of.to_owned()),
        };
    }

    let Some((table, column)) = of.rsplit_once('.') else {
        return SchemaError::UnknownTable(of.to_owned());
    };

    kept.check_column(table, column)
        .err()
        .unwrap_or_else(not_an_enum)
}
