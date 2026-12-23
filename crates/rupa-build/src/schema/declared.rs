//! What the migrations declare that a schema doesn't tell: the enums,
//! matched to its columns, since only PostgreSQL keeps them as types, and only
//! of single values; and what is said of the generated code.

use std::collections::HashMap;

use rupa_migrate::{
    BitDoubt, DatabaseSchema, DeclaredAttributes, DeclaredEnum, Engine, UnnamedSet,
};

use super::resolve::qualified;
use super::retype::retype;
use super::said::Said;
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

        let shared = (1..self.bits.len()).find(|&at| self.bits[..at].contains(&self.bits[at]));

        self.doubt = self
            .doubt
            .take()
            .or(other.doubt)
            .or_else(|| Some(BitDoubt::Contradicted(self.labels[shared?].clone())));
    }
}

/// The bits of a set column whose enum has no name.
#[derive(Debug, Clone)]
pub(super) struct UnnamedBits {
    /// The bit of each label, in the enum's order.
    pub(super) bits: Vec<u32>,
    /// Why they aren't certain, if they aren't.
    pub(super) doubt: Option<BitDoubt>,
}

/// The enums the migrations declare, which columns of a schema are theirs,
/// and the attributes of the generated code.
#[derive(Debug, Clone, Default)]
pub(super) struct Declared {
    types: Vec<DeclaredType>,
    /// The type of each column, by `table.column`.
    columns: HashMap<String, usize>,
    /// The bits of the set columns whose enum has no name, by
    /// `table.column`.
    unnamed: HashMap<String, UnnamedBits>,
    said: Said,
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

    /// Adds `attributes`, what the migrations say of the code generated of
    /// `schema`. Returns a warning for each that `schema` has nothing for.
    pub(super) fn say(
        &mut self,
        attributes: Vec<DeclaredAttributes>,
        schema: &DatabaseSchema,
    ) -> Vec<Warning> {
        self.said.add(attributes, schema)
    }

    /// What the migrations say of the generated code.
    pub(super) const fn said(&self) -> &Said {
        &self.said
    }

    /// Keeps the bits of `sets`, columns of enums without a name.
    pub(super) fn keep_bits(&mut self, sets: Vec<UnnamedSet>) {
        self.unnamed.extend(sets.into_iter().map(|set| {
            let table = qualified(set.schema.as_deref(), &set.table);

            (
                format!("{table}.{}", set.column),
                UnnamedBits {
                    bits: set.bits,
                    doubt: set.doubt,
                },
            )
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
    pub(super) fn unnamed_bits(&self, column: &str) -> Option<&UnnamedBits> {
        self.unnamed.get(column)
    }

    pub(super) fn types(&self) -> impl Iterator<Item = &DeclaredType> {
        self.types.iter()
    }
}
