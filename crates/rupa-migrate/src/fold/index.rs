//! An index of a table, and what it depends on.

use std::sync::Arc;

use rupa_core::dialect::DynDialect;
use rupa_core::schema::Index;
use rupa_sql::RenderError;
use rupa_sql::ddl::{IndexKeyPartKind, IndexKeyText};

use super::names::{self, Space};
use super::parts::Made;
use super::{expression, sqlite};
use crate::{DatabaseIndex, DatabaseIndexPart, Engine};

/// An index, as a step planned it or MySQL made it for a foreign key.
#[derive(Debug, Clone)]
pub(super) struct IndexState<M> {
    pub(super) made: Made<M>,
    pub(super) index: DatabaseIndex,
    pub(super) source: Source,
}

/// Where an index comes from, which tells what it depends on.
#[derive(Debug, Clone)]
#[cfg_attr(
    not(feature = "schema"),
    expect(dead_code, reason = "only SQL makes some of them")
)]
pub(super) enum Source {
    /// A plan step.
    Planned(PlannedIndex),
    /// SQL, or the exclusion constraint it enforces.
    Read {
        /// The columns it holds beside its key.
        included: Vec<String>,
        /// The columns of its key that no foreign key can use on MySQL, as
        /// they are in descending order or of a full-text index.
        unserving: Vec<String>,
    },
    /// MySQL, for a foreign key.
    Implicit,
}

impl Source {
    /// Whether MySQL made the index for a foreign key.
    pub(super) const fn is_implicit(&self) -> bool {
        matches!(self, Self::Implicit)
    }
}

/// An index as a step planned it.
#[derive(Debug, Clone)]
pub(super) struct PlannedIndex {
    index: Arc<Index>,
    /// Every column its key and condition name, with its name now.
    columns: Vec<(&'static str, String)>,
}

impl PlannedIndex {
    /// `index` with its columns under the names they have.
    pub(super) fn new(index: &Index, text: &IndexKeyText) -> Self {
        Self {
            index: Arc::new(index.clone()),
            columns: text
                .columns
                .iter()
                .map(|&name| (name, name.to_owned()))
                .collect(),
        }
    }

    /// Whether the key or condition names a column `same` picks.
    fn names(&self, same: impl Fn(&str) -> bool) -> bool {
        self.columns.iter().any(|(_, now)| same(now))
    }
}

impl<M> IndexState<M> {
    /// Whether the index is named `name`.
    pub(super) fn is(&self, engine: Engine, name: &str) -> bool {
        names::same(engine, Space::Index, &self.index.name, name)
    }

    /// The expressions of the key, and the condition.
    pub(super) fn expressions(&self) -> impl Iterator<Item = &str> {
        expressions(&self.index.parts, self.index.predicate.as_deref())
    }

    /// Whether the index depends on a column `same` picks, and how surely.
    /// PostgreSQL and SQLite drop such an index with the column. The text of
    /// an expression only shows which words can be columns.
    pub(super) fn depends(
        &self,
        engine: Engine,
        same: impl Fn(&str) -> bool,
    ) -> Option<Dependence> {
        match &self.source {
            Source::Planned(planned) => planned.names(same).then_some(Dependence::Certain),
            Source::Implicit => None,
            Source::Read { included, .. } => {
                let whole = self
                    .index
                    .parts
                    .iter()
                    .any(|part| part.column().is_some_and(&same));

                if whole || included.iter().any(|column| same(column)) {
                    return Some(Dependence::Certain);
                }

                self.expressions()
                    .flat_map(|text| expression::columns_on(engine, text))
                    .any(|column| same(&column))
                    .then_some(Dependence::Likely)
            }
        }
    }

    /// Renames a column in the key and condition, which PostgreSQL and
    /// SQLite rewrite. MySQL refuses it for a column an expression names.
    pub(super) fn rename_column(
        &mut self,
        engine: Engine,
        from: &str,
        to: &str,
    ) -> Result<(), RenderError> {
        let same = |name: &str| names::same(engine, Space::Column, name, from);

        for part in &mut self.index.parts {
            if let DatabaseIndexPart::Column(column) | DatabaseIndexPart::Prefix { column, .. } =
                part
                && same(column)
            {
                to.clone_into(column);
            }
        }

        if engine == Engine::MySql {
            if let Source::Read { unserving, .. } = &mut self.source {
                for column in unserving.iter_mut().filter(|column| same(column)) {
                    to.clone_into(column);
                }
            }

            return Ok(());
        }

        match &mut self.source {
            Source::Planned(planned) if planned.names(same) => {
                for (_, now) in planned.columns.iter_mut().filter(|(_, now)| same(now)) {
                    to.clone_into(now);
                }

                self.index = DatabaseIndex {
                    name: std::mem::take(&mut self.index.name),
                    ..database_index(
                        &planned.index,
                        key_text(engine, &planned.index, &planned.columns)?,
                    )
                };
            }
            Source::Read { included, .. } => {
                for column in included.iter_mut().filter(|column| same(column)) {
                    to.clone_into(column);
                }

                for text in expressions_mut(&mut self.index) {
                    *text = expression::renamed_on(engine, text, from, to);
                }
            }
            Source::Planned(_) | Source::Implicit => {}
        }

        Ok(())
    }

    /// Takes along that SQLite renames the table `from` of the index to `to`,
    /// which its expressions may name before a column.
    pub(super) fn rename_table(&mut self, from: &str, to: &str) {
        if let Source::Read { .. } = &self.source {
            for text in expressions_mut(&mut self.index) {
                *text = sqlite::moved(text, from, to);
            }
        }
    }

    /// The whole columns the key starts with that a foreign key can use on
    /// MySQL.
    pub(super) fn leading(&self) -> Vec<&str> {
        let unserving: &[String] = match &self.source {
            Source::Read { unserving, .. } => unserving,
            Source::Planned(_) | Source::Implicit => &[],
        };

        self.index
            .parts
            .iter()
            .map_while(DatabaseIndexPart::column)
            .take_while(|column| !unserving.iter().any(|own| own == column))
            .collect()
    }

    /// The columns of the key, if it has no expression.
    pub(super) fn columns(&self) -> Option<Vec<&str>> {
        self.index
            .parts
            .iter()
            .map(DatabaseIndexPart::column)
            .collect()
    }
}

/// The expressions among `parts` of a key, and the condition `predicate`.
pub(super) fn expressions<'a>(
    parts: &'a [DatabaseIndexPart],
    predicate: Option<&'a str>,
) -> impl Iterator<Item = &'a str> {
    let parts = parts.iter().filter_map(|part| match part {
        DatabaseIndexPart::Expression(text) => Some(text.as_str()),
        _ => None,
    });

    parts.chain(predicate)
}

/// The expressions of the key of `index`, and the condition.
fn expressions_mut(index: &mut DatabaseIndex) -> impl Iterator<Item = &mut String> {
    let parts = index.parts.iter_mut().filter_map(|part| match part {
        DatabaseIndexPart::Expression(text) => Some(text),
        _ => None,
    });

    parts.chain(&mut index.predicate)
}

/// How surely an index depends on a column.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Dependence {
    /// The key or the condition names it.
    Certain,
    /// A word in an expression is spelled like it.
    Likely,
}

pub(super) fn key_text(
    engine: Engine,
    index: &Index,
    renamed: &[(&'static str, String)],
) -> Result<IndexKeyText, RenderError> {
    rupa_sql::ddl::index_key_text(index, renamed, &DynDialect::new(engine.dialect()))
}

/// `index` as a database reports it, with its key written as `text`.
pub(super) fn database_index(index: &Index, text: IndexKeyText) -> DatabaseIndex {
    let parts = text
        .parts
        .into_iter()
        .map(|part| {
            if part.kind == IndexKeyPartKind::Column {
                DatabaseIndexPart::Column(part.text)
            } else {
                DatabaseIndexPart::Expression(part.text)
            }
        })
        .collect();

    DatabaseIndex {
        unique: index.unique,
        predicate: text.predicate,
        ..DatabaseIndex::new(index.name, parts)
    }
}
