//! The enum made of the types and columns given it.

use std::borrow::Cow;
use std::mem;

use rupa_migrate::Engine;

use super::super::model::{EnumItem, EnumKind, Storage};
use super::super::said::Said;
use super::super::text::Site;
use super::super::warning::Warning;
use super::super::{EnumOptions, Named, SchemaError, casing, derives, names, text};
use super::bits;
use super::candidates::{Candidate, Origin};

/// The enum `name` of the candidates `parts`, generated with `options` or
/// the application's, once their labels and bits on `engine` are found to
/// agree. A generated one has what `said` has of its types; the application's
/// is written by hand.
pub(super) fn item<'a>(
    engine: Engine,
    name: &str,
    options: Option<&EnumOptions>,
    parts: &[&Candidate<'a>],
    said: &'a Said,
    warnings: &mut Vec<Warning>,
) -> Result<EnumItem<'a>, SchemaError> {
    let default = EnumOptions::new();
    let options = options.unwrap_or(&default);
    let defaulted = options.of.is_empty();
    let first = parts[0];
    let storage = storage(name, options, parts)?;
    let declared = parts.iter().find_map(|part| part.declared);
    let kind = match options.existing {
        true => EnumKind::Existing,
        false => EnumKind::Generated,
    };
    let bits = bits::of(engine, name, kind, parts, warnings)?;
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
    let keys = match kind {
        EnumKind::Generated => type_keys(parts),
        EnumKind::Existing => Vec::new(),
    };
    let members = first
        .labels
        .iter()
        .map(|label| said.type_member(&keys, label))
        .collect::<Result<_, _>>()?;
    let mut own = said.types(&keys)?;
    let docs = mem::take(&mut own.docs);
    let (derives, attributes) = derives::of_type(
        Site::named_type("EnumOptions::derive", name),
        Site::named_type("EnumOptions::attribute", name),
        &options.derives,
        &options.attributes,
        own,
        match storage {
            Storage::Label => &derives::ENUM,
            Storage::Bits => &derives::SET_ENUM,
        },
    )?;

    Ok(EnumItem {
        name: rust,
        kind,
        ty: parts.iter().find_map(|part| match part.origin {
            Origin::Type(ty) => Some(ty),
            Origin::Column | Origin::Declared => None,
        }),
        declared: declared.map(|declared| declared.key.as_str()),
        columns: parts
            .iter()
            .filter(|part| part.is_column())
            .map(|part| part.key.to_string())
            .collect(),
        labels: first.labels,
        variants,
        said: members,
        bits,
        casing,
        storage,
        docs,
        derives,
        attributes,
        users: Vec::new(),
        alike: Vec::new(),
    })
}

/// The names of the types `parts` are of, as the migrations have them.
fn type_keys<'p>(parts: &'p [&Candidate<'_>]) -> Vec<&'p str> {
    let mut keys: Vec<&str> = Vec::new();

    for part in parts {
        let own = match part.origin {
            Origin::Type(_) => Some(part.key.as_ref()),
            Origin::Column | Origin::Declared => None,
        };
        let declared = part.declared.map(|declared| declared.key.as_str());

        for key in own.into_iter().chain(declared) {
            if !keys.contains(&key) {
                keys.push(key);
            }
        }
    }

    keys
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
    let source: Cow<'_, str> = match (candidate.origin, candidate.declared) {
        (Origin::Type(ty), _) => Cow::Borrowed(&ty.name),
        (_, Some(declared)) => Cow::Borrowed(&declared.name),
        (_, None) => Cow::Owned(candidate.key.replace('.', "_")),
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
