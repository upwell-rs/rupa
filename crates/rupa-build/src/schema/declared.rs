//! The enums the migrations declare, matched to the columns of a schema:
//! only PostgreSQL keeps them as types, and only of single values.

use std::collections::HashMap;

use rupa_migrate::{BitDoubt, DatabaseSchema, DeclaredEnum, Engine, UnnamedSet};

use super::resolve::qualified;
use super::retype::retype;
use super::warning::Warning;

/// An enum the migrations declare.
#[derive(Debug, Clone)]
pub(super) struct DeclaredType {
    /// `name`, or `schema.name`.
    pub(super) key: String,
    pub(super) name: String,
    pub(super) labels: Vec<String>,
    /// Why the bits aren't certain, if they aren't.
    pub(super) doubt: Option<BitDoubt>,
    /// The bit of each label in a set of the enum.
    bits: Vec<u32>,
}

impl DeclaredType {
    /// The bit a set of the enum keeps for `label`, if it has the label.
    pub(super) fn bit(&self, label: &str) -> Option<u32> {
        let at = self.labels.iter().position(|own| own == label)?;

        self.bits.get(at).copied()
    }

    /// Whether `other`, which another catalog declares, is this enum. Only
    /// PostgreSQL has one type of a name.
    fn is(&self, engine: Engine, other: &Self) -> bool {
        self.key == other.key && (engine == Engine::Postgres || self.labels == other.labels)
    }

    /// Takes the labels of `other`, the same enum as another catalog
    /// declares it.
    fn merge(&mut self, other: Self) {
        for (label, bit) in other.labels.into_iter().zip(other.bits) {
            match self.bit(&label) {
                Some(own) if own != bit => self.doubt = Some(BitDoubt::Contradicted(label)),
                Some(_) => {}
                None => {
                    self.labels.push(label);
                    self.bits.push(bit);
                }
            }
        }

        self.doubt = self.doubt.take().or(other.doubt);
    }
}

/// The enums the migrations declare, and which columns of a schema are
/// theirs.
#[derive(Debug, Clone, Default)]
pub(super) struct Declared {
    types: Vec<DeclaredType>,
    /// The type of each column, by `table.column`.
    columns: HashMap<String, usize>,
    /// The bits of the set columns of enums without a name, by
    /// `table.column`.
    unnamed: HashMap<String, Vec<u32>>,
}

impl Declared {
    /// Adds `enums`, matching them to the columns of `schema`, and gives each
    /// column the type its enum has on the engine. Returns a warning for each
    /// column the schema no longer has as the migrations made it.
    pub(super) fn apply(
        &mut self,
        enums: Vec<DeclaredEnum>,
        schema: &mut DatabaseSchema,
    ) -> Vec<Warning> {
        let mut warnings = Vec::new();

        for found in enums {
            let (labels, bits): (Vec<String>, Vec<u32>) = found
                .labels
                .into_iter()
                .map(|label| (label.name, label.bit))
                .unzip();
            let ty = DeclaredType {
                key: qualified(found.schema.as_deref(), &found.name).into_owned(),
                name: found.name,
                labels,
                doubt: found.doubt,
                bits,
            };
            let known = self.types.iter().position(|own| own.is(schema.engine, &ty));
            let at = known.unwrap_or(self.types.len());

            for column in &found.columns {
                match retype(schema, &ty, column) {
                    Ok(name) => {
                        self.columns.insert(name, at);
                    }
                    Err(warning) => warnings.push(warning),
                }
            }

            match known {
                Some(known) => self.types[known].merge(ty),
                None => self.types.push(ty),
            }
        }

        warnings
    }

    /// Keeps the bits of `sets`, columns of enums without a name.
    pub(super) fn keep_bits(&mut self, sets: Vec<UnnamedSet>) {
        self.unnamed.extend(sets.into_iter().map(|set| {
            let table = qualified(set.schema.as_deref(), &set.table);

            (format!("{table}.{}", set.column), set.bits)
        }));
    }

    /// The enum of the column `table.column`.
    pub(super) fn of_column(&self, column: &str) -> Option<&DeclaredType> {
        self.columns.get(column).map(|&at| &self.types[at])
    }

    /// The enum of the type `key`.
    pub(super) fn of_type(&self, key: &str) -> Option<&DeclaredType> {
        self.types.iter().find(|ty| ty.key == key)
    }

    /// The bits of the set column `table.column`, whose enum has no name.
    pub(super) fn unnamed_bits(&self, column: &str) -> Option<&[u32]> {
        self.unnamed.get(column).map(Vec::as_slice)
    }

    pub(super) fn types(&self) -> impl Iterator<Item = &DeclaredType> {
        self.types.iter()
    }
}
