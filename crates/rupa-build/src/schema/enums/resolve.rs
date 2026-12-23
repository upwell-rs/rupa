//! Which types and columns share each enum.

use rupa_migrate::{DatabaseSchema, Engine};

use super::super::declared::Declared;
use super::super::kept::Kept;
use super::super::model::EnumItem;
use super::super::overrides::Overrides;
use super::super::{EnumOptions, SchemaError, SchemaOptions};
use super::candidates::{Candidate, candidates, members};
use super::item::item;

/// The enums of `schema`, in the order of the types and columns they are
/// for, each with the MySQL columns given it.
pub(in crate::schema) fn resolve<'a>(
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
    kept: &Kept<'a>,
    overrides: &Overrides<'_>,
    declared: &'a Declared,
) -> Result<Vec<EnumItem<'a>>, SchemaError> {
    let candidates = candidates(schema, kept, overrides, declared);
    let mut claimed: Vec<Option<usize>> = vec![None; candidates.len()];
    let mut groups: Vec<(&str, Option<&EnumOptions>, Vec<usize>)> = Vec::new();

    for (name, enum_options) in &options.enumerations {
        let mut members = members(schema, kept, &candidates, name, enum_options)?;

        if schema.engine == Engine::Postgres {
            add_sets(&mut members, &candidates);
        }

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

    let free = |index: usize| claimed[index].is_none() && !candidates[index].overridden;
    let unclaimed = (0..candidates.len()).filter(|&index| free(index));
    let mut shared: Vec<Vec<usize>> = Vec::new();

    for index in unclaimed {
        match shared
            .iter_mut()
            .find(|members| candidates[members[0]].is_declared_as(&candidates[index]))
        {
            Some(members) => members.push(index),
            None => shared.push(vec![index]),
        }
    }

    groups.extend(shared.into_iter().map(|members| {
        let first = &candidates[members[0]];
        let name = first
            .declared
            .map_or(first.key.as_ref(), |declared| declared.key.as_str());

        (name, None, members)
    }));

    groups.sort_by_key(|(_, _, members)| members.iter().min().copied());
    groups
        .into_iter()
        .map(|(name, enum_options, members)| {
            let parts: Vec<&Candidate<'a>> = members.iter().map(|&m| &candidates[m]).collect();

            item(name, enum_options, &parts)
        })
        .collect()
}

/// Adds to the members of an enum the set columns of the PostgreSQL types
/// among them.
fn add_sets(members: &mut Vec<usize>, candidates: &[Candidate<'_>]) {
    let sets: Vec<usize> = (0..candidates.len())
        .filter(|&index| {
            let candidate = &candidates[index];

            candidate.column
                && !candidate.overridden
                && !members.contains(&index)
                && members
                    .iter()
                    .any(|&member| candidates[member].is_declared_as(candidate))
        })
        .collect();

    members.extend(sets);
}
