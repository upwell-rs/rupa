//! The bits an enum's sets keep for its labels, which only PostgreSQL and
//! SQLite store: MySQL stores the labels.

use rupa_migrate::{BitDoubt, Engine};

use super::super::SchemaError;
use super::super::model::EnumKind;
use super::super::warning::Warning;
use super::candidates::Candidate;

/// The bit of each label of the enum `name` of the candidates `parts`, which
/// `kind` says who writes.
///
/// Sets that would be read as other labels are refused: two that keep
/// different bits, and one of an enum to generate whose bits the migrations
/// don't settle.
pub(super) fn of(
    engine: Engine,
    name: &str,
    kind: EnumKind,
    parts: &[&Candidate<'_>],
    warnings: &mut Vec<Warning>,
) -> Result<Vec<u32>, SchemaError> {
    let stored = engine != Engine::MySql;
    let mut sets = parts.iter().filter(|part| part.set);
    let first = sets.next();
    let bits = own(first.unwrap_or(&parts[0]));

    if let Some(first) = first
        && let Some(second) = sets.find(|set| stored && own(set) != bits)
    {
        return Err(SchemaError::SetBits {
            enumeration: name.to_owned(),
            first: first.key.to_string(),
            second: second.key.to_string(),
        });
    }

    if kind == EnumKind::Existing {
        return Ok(bits);
    }

    for part in parts {
        match doubt(part) {
            Some(doubt) if stored && part.set => return Err(refusal(name, &doubt)),
            Some(doubt) => {
                let warning = warning(name, &doubt, first.is_some());

                warnings.extend(warning.filter(|warning| !warnings.contains(warning)));
            }
            None => {}
        }
    }

    Ok(bits)
}

/// The bit of each label of `part`: as the migrations declare them, or else
/// their positions.
fn own(part: &Candidate<'_>) -> Vec<u32> {
    let declared = part.declared.and_then(|declared| {
        part.labels
            .iter()
            .map(|label| declared.bit(label))
            .collect()
    });
    let unnamed = part
        .unnamed_bits
        .map(|own| &own.bits)
        .filter(|bits| bits.len() == part.labels.len());

    declared
        .or_else(|| unnamed.cloned())
        .unwrap_or_else(|| (0..).take(part.labels.len()).collect())
}

/// Why the bits of `part` aren't certain, if they aren't.
fn doubt(part: &Candidate<'_>) -> Option<BitDoubt> {
    let Some(declared) = part.declared else {
        return part.unnamed_bits?.doubt.clone();
    };
    let untold = || {
        part.labels
            .iter()
            .find(|label| declared.bit(label).is_none())
            .map(|label| BitDoubt::Untold(label.clone()))
    };

    declared.doubt.clone().or_else(untold)
}

fn refusal(name: &str, doubt: &BitDoubt) -> SchemaError {
    let enumeration = name.to_owned();
    let label = doubt.label().to_owned();

    match doubt {
        BitDoubt::Contradicted(_) => SchemaError::ContradictedBits { enumeration, label },
        _ => SchemaError::UntoldBits { enumeration, label },
    }
}

/// What to say of `doubt` where no column stores bits. An untold one only
/// counts if the bits are written at all, for a set.
fn warning(name: &str, doubt: &BitDoubt, has_set: bool) -> Option<Warning> {
    let enumeration = name.to_owned();
    let label = doubt.label().to_owned();

    match doubt {
        BitDoubt::Contradicted(_) => Some(Warning::ContradictedBits { enumeration, label }),
        _ => has_set.then_some(Warning::UntoldBits { enumeration, label }),
    }
}
