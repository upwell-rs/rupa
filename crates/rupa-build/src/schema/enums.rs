//! The enums of a schema: one per PostgreSQL enum type, and one per MySQL
//! `ENUM` or `SET` column unless options share one between columns.

use rupa_migrate::{DatabaseColumnType, DatabaseSchema, DatabaseTypeKind, Engine};

use super::model::{EnumItem, EnumKind, Storage};
use super::resolve::qualified;
use super::text::Site;
use super::types::Kept;
use super::{EnumOptions, Named, SchemaError, SchemaOptions, casing, derives, names, text};

/// A type or column an enum can be made for: how options name it, its
/// labels, and whether it is a `SET`.
struct Candidate<'a> {
    key: String,
    labels: &'a [String],
    set: bool,
    ty: Option<&'a rupa_migrate::DatabaseType>,
}

/// The enums of `schema`, in the order of the types and columns they are
/// for, each with the MySQL columns given it.
pub(super) fn resolve<'a>(
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
    kept: &Kept<'a>,
) -> Result<Vec<EnumItem<'a>>, SchemaError> {
    let candidates = candidates(schema, kept);
    let mut claimed: Vec<Option<usize>> = vec![None; candidates.len()];
    let mut groups: Vec<(&str, Option<&EnumOptions>, Vec<usize>)> = Vec::new();

    for (name, enum_options) in &options.enumerations {
        let members = members(schema, kept, &candidates, name, enum_options)?;

        for &member in &members {
            if let Some(first) = claimed[member] {
                return Err(SchemaError::SharedTwice {
                    of: candidates[member].key.clone(),
                    first: groups[first].0.to_owned(),
                    second: name.clone(),
                });
            }

            claimed[member] = Some(groups.len());
        }

        groups.push((name, Some(enum_options), members));
    }

    for (index, candidate) in candidates.iter().enumerate() {
        if claimed[index].is_none() {
            groups.push((&candidate.key, None, vec![index]));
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
/// columns of the tables and columns `kept`.
fn candidates<'a>(schema: &'a DatabaseSchema, kept: &Kept<'a>) -> Vec<Candidate<'a>> {
    let types = schema.types.iter().filter_map(|ty| match &ty.kind {
        DatabaseTypeKind::Enum(labels) => Some(Candidate {
            key: qualified(ty.schema.as_deref(), &ty.name).into_owned(),
            labels,
            set: false,
            ty: Some(ty),
        }),
        _ => None,
    });
    let columns = kept.columns().filter_map(|(label, column)| {
        let (labels, set) = match &column.ty {
            DatabaseColumnType::Enum(labels) => (labels, false),
            DatabaseColumnType::Set(labels) => (labels, true),
            _ => return None,
        };

        Some(Candidate {
            key: format!("{label}.{}", column.name),
            labels,
            set,
            ty: None,
        })
    });

    types.chain(columns).collect()
}

/// The candidates the options of the enum `name` give it, once they are
/// found to name only enums, and one type on PostgreSQL.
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
        match candidates.iter().position(|candidate| candidate.key == *of) {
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
            first: candidates[*first].key.clone(),
            second: candidates[*second].key.clone(),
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
        return match schema
            .types
            .iter()
            .any(|ty| qualified(ty.schema.as_deref(), &ty.name) == of)
        {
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
    let storage = match parts.iter().any(|part| part.set) {
        true => Storage::Bits,
        false => Storage::Label,
    };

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
    let derive_site = Site::named_type("EnumOptions::derive", name);
    let given = options
        .derives
        .iter()
        .map(|path| text::derive(derive_site, path))
        .collect::<Result<Vec<_>, _>>()?;
    let built_in = match storage {
        Storage::Label => derives::ENUM.as_slice(),
        Storage::Bits => derives::SET_ENUM.as_slice(),
    };
    let attribute_site = Site::named_type("EnumOptions::attribute", name);
    let attributes = options
        .attributes
        .iter()
        .map(|attribute| text::attributes(attribute_site, attribute))
        .collect::<Result<_, _>>()?;

    Ok(EnumItem {
        name: rust,
        kind,
        ty: first.ty,
        columns: parts
            .iter()
            .filter(|part| part.ty.is_none())
            .map(|part| part.key.clone())
            .collect(),
        labels: first.labels,
        variants,
        casing,
        storage,
        derives: derives::kept(&given, built_in)?,
        attributes,
        users: Vec::new(),
        alike: Vec::new(),
    })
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
    let source = match candidate.ty {
        Some(ty) => ty.name.clone(),
        None => candidate.key.replace('.', "_"),
    };

    names::type_name(&source).ok_or_else(|| SchemaError::NoName {
        what: Named::Type,
        name: candidate.key.clone(),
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
            first: first.key.clone(),
            second: part.key.clone(),
            first_only,
            second_only,
        });
    }

    if storage == Storage::Bits && first.labels != part.labels {
        return Err(SchemaError::LabelOrder {
            enumeration: name.to_owned(),
            first: first.key.clone(),
            second: part.key.clone(),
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
