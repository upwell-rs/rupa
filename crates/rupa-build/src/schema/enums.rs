//! The enums of a schema: one per PostgreSQL enum type, and one per MySQL
//! `ENUM` or `SET` column unless options share one between columns.

use std::borrow::Cow;

use rupa_migrate::{DatabaseColumnType, DatabaseSchema, DatabaseType, DatabaseTypeKind, Engine};

use super::kept::Kept;
use super::model::{EnumItem, EnumKind, Storage};
use super::overrides::Overrides;
use super::resolve::type_key;
use super::text::Site;
use super::{EnumOptions, Named, SchemaError, SchemaOptions, casing, derives, names, text};

/// A type or column an enum can be made for: how options name it, its
/// labels, and whether it is a `SET`.
struct Candidate<'a> {
    key: Cow<'a, str>,
    labels: &'a [String],
    set: bool,
    ty: Option<&'a DatabaseType>,
    /// A MySQL column whose Rust type the options set, which gets no enum.
    overridden: bool,
}

/// The enums of `schema`, in the order of the types and columns they are
/// for, each with the MySQL columns given it.
pub(super) fn resolve<'a>(
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
    kept: &Kept<'a>,
    overrides: &Overrides<'_>,
) -> Result<Vec<EnumItem<'a>>, SchemaError> {
    let candidates = candidates(schema, kept, overrides);
    let mut claimed: Vec<Option<usize>> = vec![None; candidates.len()];
    let mut groups: Vec<(&str, Option<&EnumOptions>, Vec<usize>)> = Vec::new();

    for (name, enum_options) in &options.enumerations {
        let members = members(schema, kept, &candidates, name, enum_options)?;

        for &member in &members {
            if let Some(first) = claimed[member] {
                return Err(SchemaError::SharedTwice {
                    of: candidates[member].key.to_string(),
                    first: groups[first].0.to_owned(),
                    second: name.clone(),
                });
            }

            claimed[member] = Some(groups.len());
        }

        groups.push((name, Some(enum_options), members));
    }

    for (index, candidate) in candidates.iter().enumerate() {
        if claimed[index].is_none() && !candidate.overridden {
            groups.push((candidate.key.as_ref(), None, vec![index]));
        }
    }

    groups.sort_by_key(|(_, _, members)| members.iter().min().copied());
    groups
        .into_iter()
        .map(|(name, enum_options, members)| {
            let parts: Vec<&Candidate<'a>> = members.iter().map(|&m| &candidates[m]).collect();

            item(name, enum_options, &parts)
        })
        .collect()
}

/// The PostgreSQL enum types of `schema`, then the MySQL `ENUM` and `SET`
/// columns of the tables and columns `kept`, marked if `overrides` give
/// them another type.
fn candidates<'a>(
    schema: &'a DatabaseSchema,
    kept: &Kept<'a>,
    overrides: &Overrides<'_>,
) -> Vec<Candidate<'a>> {
    let types = schema.types.iter().filter_map(|ty| match &ty.kind {
        DatabaseTypeKind::Enum(labels) => Some(Candidate {
            key: type_key(ty),
            labels,
            set: false,
            ty: Some(ty),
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

        Some(Candidate {
            key: Cow::Owned(format!("{}.{}", kept.label, kept.column.name)),
            labels,
            set,
            ty: None,
            overridden: overrides.of(kept.given, &kept.column.declared).is_some(),
        })
    });

    types.chain(columns).collect()
}

/// The candidates the options of the enum `name` give it, once they are
/// found to name only enums, one type on PostgreSQL, and no column whose
/// type the options set.
fn members(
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

    if schema.engine == Engine::Postgres
        && let [first, second, ..] = members.as_slice()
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

/// The enum `name` of the candidates `parts`, generated with `options` or
/// the application's, once their labels are found to agree.
fn item<'a>(
    name: &str,
    options: Option<&EnumOptions>,
    parts: &[&Candidate<'a>],
) -> Result<EnumItem<'a>, SchemaError> {
    let default = EnumOptions::new();
    let options = options.unwrap_or(&default);
    let defaulted = options.of.is_empty();
    let first = parts[0];
    let storage = storage(name, options, parts)?;
    let kind = match options.existing {
        true => EnumKind::Existing,
        false => EnumKind::Generated,
    };
    let site = Site::named_type("SchemaOptions::enumeration", name);
    let rust = match (kind, defaulted) {
        (EnumKind::Existing, _) => existing(name, options, site)?,
        (EnumKind::Generated, false) => text::identifier(site, name)?,
        (EnumKind::Generated, true) => default_name(first)?,
    };
    let variants = match kind {
        EnumKind::Generated => variants(&rust, first.labels, options)?,
        EnumKind::Existing => Vec::new(),
    };
    let casing = casing::choose(&variants, first.labels);
    let (derives, attributes) = derives::of_type(
        Site::named_type("EnumOptions::derive", name),
        Site::named_type("EnumOptions::attribute", name),
        &options.derives,
        &options.attributes,
        match storage {
            Storage::Label => &derives::ENUM,
            Storage::Bits => &derives::SET_ENUM,
        },
    )?;

    Ok(EnumItem {
        name: rust,
        kind,
        ty: first.ty,
        columns: parts
            .iter()
            .filter(|part| part.ty.is_none())
            .map(|part| part.key.to_string())
            .collect(),
        labels: first.labels,
        variants,
        casing,
        storage,
        derives,
        attributes,
        users: Vec::new(),
        alike: Vec::new(),
    })
}

/// How the columns of the enum `name` of the candidates `parts` store it,
/// once the candidates are found to have labels, the same as the first's,
/// and every label `options` name a variant for.
fn storage(
    name: &str,
    options: &EnumOptions,
    parts: &[&Candidate<'_>],
) -> Result<Storage, SchemaError> {
    let first = parts[0];
    let storage = match parts.iter().any(|part| part.set) {
        true => Storage::Bits,
        false => Storage::Label,
    };

    if first.labels.is_empty() {
        return Err(SchemaError::EmptyEnum(first.key.to_string()));
    }

    for part in &parts[1..] {
        agree(name, first, part, storage)?;
    }

    if let Some((label, _)) = options
        .variants
        .iter()
        .find(|(label, _)| !first.labels.contains(label))
    {
        return Err(SchemaError::UnknownLabel {
            enumeration: name.to_owned(),
            label: label.clone(),
        });
    }

    Ok(storage)
}

/// The path of the application's enum `name`, once `options` are found to
/// give it nothing only a generated enum takes.
fn existing(name: &str, options: &EnumOptions, site: Site<'_>) -> Result<String, SchemaError> {
    if !(options.variants.is_empty() && options.derives.is_empty() && options.attributes.is_empty())
    {
        return Err(SchemaError::Existing(name.to_owned()));
    }

    text::rust_type(site, name)
}

/// The name of the enum of a type or column no options name: the type, or
/// the table and column, in PascalCase.
fn default_name(candidate: &Candidate<'_>) -> Result<String, SchemaError> {
    let source: Cow<'_, str> = match candidate.ty {
        Some(ty) => Cow::Borrowed(&ty.name),
        None => Cow::Owned(candidate.key.replace('.', "_")),
    };

    names::type_name(&source).ok_or_else(|| SchemaError::NoName {
        what: Named::Type,
        name: candidate.key.to_string(),
        option: "SchemaOptions::enumeration",
    })
}

/// Refuses `part` given the enum `name` with `first` if their labels
/// differ, or are in another order where a `SET` matches them by position.
fn agree(
    name: &str,
    first: &Candidate<'_>,
    part: &Candidate<'_>,
    storage: Storage,
) -> Result<(), SchemaError> {
    let only = |a: &[String], b: &[String]| -> Box<[String]> {
        a.iter()
            .filter(|label| !b.contains(label))
            .cloned()
            .collect()
    };
    let first_only = only(first.labels, part.labels);
    let second_only = only(part.labels, first.labels);

    if !(first_only.is_empty() && second_only.is_empty()) {
        return Err(SchemaError::LabelsDiffer {
            enumeration: name.to_owned(),
            first: first.key.to_string(),
            second: part.key.to_string(),
            first_only,
            second_only,
        });
    }

    if storage == Storage::Bits && first.labels != part.labels {
        return Err(SchemaError::LabelOrder {
            enumeration: name.to_owned(),
            first: first.key.to_string(),
            second: part.key.to_string(),
        });
    }

    Ok(())
}

/// The variant of each of `labels`: as the options name it, or the label in
/// PascalCase. Labels without a name, or two with one, are refused.
fn variants(
    enumeration: &str,
    labels: &[String],
    options: &EnumOptions,
) -> Result<Vec<String>, SchemaError> {
    let site = Site::named_type("EnumOptions::variant", enumeration);
    let mut variants: Vec<String> = Vec::with_capacity(labels.len());

    for (index, label) in labels.iter().enumerate() {
        let variant = match options.variants.iter().find(|(given, _)| given == label) {
            Some((_, name)) => text::identifier(site, name)?,
            None => names::type_name(label).ok_or_else(|| SchemaError::NoName {
                what: Named::Label,
                name: format!("{enumeration}: {label:?}"),
                option: "EnumOptions::variant",
            })?,
        };

        if let Some(earlier) = variants
            .iter()
            .position(|other| names::unraw(other) == names::unraw(&variant))
        {
            return Err(SchemaError::Collision {
                what: Named::Label,
                rust: variant,
                first: labels[earlier].clone(),
                second: labels[index].clone(),
                option: "EnumOptions::variant",
            });
        }

        variants.push(variant);
    }

    Ok(variants)
}
