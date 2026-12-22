//! What MySQL alone does with keys: the indexes it makes for foreign keys,
//! which key serves one, and the numbers in the names it gives.

use super::generated::{NamedBy, borrowed};
use super::index::{IndexState, Source};
use super::names::{self, Space};
use super::parts::{KeyKind, TableState};
use crate::{DatabaseIndex, DatabaseIndexPart};

/// What MySQL names after the table it is of, with a number.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Numbered {
    Foreign,
    Check,
}

impl Numbered {
    /// The start of the names it gives those of `table`, which it renames
    /// with the table.
    fn prefix(self, table: &str) -> String {
        match self {
            Self::Foreign => format!("{table}_ibfk_"),
            Self::Check => format!("{table}_chk_"),
        }
    }

    /// The number `rest`, the end of a name after the prefix, starts with. That
    /// of a foreign key is all of it, without a leading zero.
    fn number(self, rest: &str) -> Option<u32> {
        let digits = rest.trim_start_matches(|c: char| c.is_ascii_digit());
        let digits = &rest[..rest.len() - digits.len()];
        let counts =
            self == Self::Check || (digits.len() == rest.len() && !digits.starts_with('0'));

        digits.parse().ok().filter(|_| counts)
    }

    /// The name of the one with `number` of `table`.
    pub(super) fn name(self, table: &str, number: u32) -> String {
        format!("{}{number}", self.prefix(table))
    }
}

impl<M> TableState<M> {
    /// The highest number in a name MySQL gave one of `kind`, or 0. The next
    /// one it names has the number after it.
    pub(super) fn highest(&self, kind: Numbered) -> u32 {
        let prefix = kind.prefix(&self.name);
        let foreign = self
            .foreign_keys
            .iter()
            .filter(|_| kind == Numbered::Foreign)
            .filter_map(|own| own.key.name.as_deref());
        let checks = self
            .constraints
            .iter()
            .filter(|own| kind == Numbered::Check && own.kind == KeyKind::Check)
            .filter_map(|own| own.name.as_deref());

        foreign
            .chain(checks)
            .filter_map(|name| name.strip_prefix(&prefix))
            .filter_map(|rest| kind.number(rest))
            .max()
            .unwrap_or(0)
    }

    /// Gives what is named after the table the names it has once the table is
    /// `to`.
    pub(super) fn rename_numbered(&mut self, to: &str) {
        let table = &self.name;
        let rename = |kind: Numbered, name: &mut Option<String>| {
            if let Some(rest) = name
                .as_deref()
                .and_then(|name| name.strip_prefix(&kind.prefix(table)))
            {
                *name = Some(format!("{}{rest}", kind.prefix(to)));
            }
        };

        for own in &mut self.foreign_keys {
            rename(Numbered::Foreign, &mut own.key.name);
        }

        for own in &mut self.constraints {
            if own.kind == KeyKind::Check {
                rename(Numbered::Check, &mut own.name);
            }
        }
    }
}

impl<M: Clone> super::Context<M> {
    /// Makes the index of a foreign key over `columns` of the table `at`,
    /// unless another starts with them. It is named `name`, or after the first
    /// column, and takes the place of those it made that it serves as well.
    pub(super) fn implicit_index(
        &mut self,
        by: &M,
        at: usize,
        columns: &[String],
        name: Option<&str>,
    ) {
        let columns = borrowed(columns);
        let Some(&first) = columns.first() else {
            return;
        };
        let served = self.key_columns(at).iter().any(|(key, implicit)| {
            self.starts(key, &columns) && !(*implicit && key.len() == columns.len())
        });

        if served {
            return;
        }

        self.retire_for(at, std::slice::from_ref(&columns));

        let named = NamedBy::of(name);
        let taken = |name: &str| self.index_taken(&self.tables[at], name);
        let name = name.map_or_else(|| names::mysql_index(first, taken), str::to_owned);
        let parts = columns
            .iter()
            .map(|&column| DatabaseIndexPart::Column(column.to_owned()))
            .collect();
        let made = self.named(by, at, named);

        self.tables[at].indexes.push(IndexState {
            made,
            index: DatabaseIndex::new(name, parts),
            source: Source::Implicit,
        });
    }

    /// Drops the indexes MySQL made for foreign keys of the table `at` that
    /// another key or index now serves.
    pub(super) fn retire_implicit(&mut self, at: usize) {
        let keys: Vec<Vec<String>> = self
            .key_columns(at)
            .into_iter()
            .filter(|(_, implicit)| !implicit)
            .map(|(key, _)| key.into_iter().map(str::to_owned).collect())
            .collect();
        let keys: Vec<Vec<&str>> = keys.iter().map(|key| borrowed(key)).collect();

        self.retire_for(at, &keys);
    }

    /// Drops the indexes MySQL made for foreign keys of the table `at` that
    /// one of `keys`, each the columns of an index, serves.
    pub(super) fn retire_for(&mut self, at: usize, keys: &[Vec<&str>]) {
        let mut indexes = std::mem::take(&mut self.tables[at].indexes);

        indexes.retain(|index| {
            let served = index
                .columns()
                .filter(|_| index.source.is_implicit())
                .is_some_and(|columns| keys.iter().any(|key| self.starts(key, &columns)));

            !served
        });
        self.tables[at].indexes = indexes;
    }

    /// The columns each key and index of the table `at` starts with that a
    /// foreign key can use, and whether it is an index MySQL made for one.
    fn key_columns(&self, at: usize) -> Vec<(Vec<&str>, bool)> {
        let state = &self.tables[at];
        let indexes = state
            .indexes
            .iter()
            .map(|index| (index.leading(), index.source.is_implicit()));
        let keys = state
            .constraints
            .iter()
            .filter(|constraint| constraint.kind.is_indexed())
            .map(|constraint| (borrowed(&constraint.columns), false));

        keys.chain(indexes).collect()
    }

    /// Whether `key` starts with `columns`.
    pub(super) fn starts(&self, key: &[&str], columns: &[&str]) -> bool {
        !columns.is_empty()
            && key.len() >= columns.len()
            && key
                .iter()
                .zip(columns)
                .all(|(a, b)| self.same(Space::Column, a, b))
    }
}
