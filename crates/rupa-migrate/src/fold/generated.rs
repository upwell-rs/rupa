//! The keys an engine names itself, the indexes MySQL makes for foreign keys,
//! and which key serves one.

use rupa_core::schema::{ForeignKey, ReferentialAction};

use super::Mode;
use super::index::{IndexState, Source};
use super::names::{self, Name, Space};
use super::parts::{ConstraintState, ForeignKeyState, KeyKind, Made, TableState, Value};
use crate::{
    DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart, DatabaseReferentialAction, Engine,
    Supplied,
};

/// Who gives a key or index its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum NamedBy {
    /// What creates it.
    Statement,
    /// The engine, as nothing else does.
    Engine,
}

impl NamedBy {
    /// Who names what a step or statement calls `name`.
    pub(super) const fn of(name: Option<&str>) -> Self {
        match name {
            Some(_) => Self::Statement,
            None => Self::Engine,
        }
    }
}

impl<M: Clone> super::Context<M> {
    /// The primary key over `columns`. Only PostgreSQL gives it a name one
    /// can use, unless SQL gave it `name`.
    pub(super) fn primary_key(
        &mut self,
        by: &M,
        at: usize,
        name: Option<String>,
        columns: Vec<String>,
        included: Vec<String>,
    ) {
        let made = self.named(by, at, NamedBy::of(name.as_deref()));
        let name = name.or_else(|| {
            (self.engine == Engine::Postgres).then(|| {
                names::postgres(&self.tables[at].name, None, "pkey", |name| {
                    self.index_name_taken(at, name)
                })
            })
        });

        self.push_constraint(
            at,
            ConstraintState {
                made,
                name,
                kind: KeyKind::Primary,
                columns,
                included,
                text: None,
            },
        );
    }

    /// The unique constraint over `columns` that SQL or a step left without a
    /// name, under the one the engine gives it. SQLite gives it none.
    pub(super) fn unnamed_unique(
        &mut self,
        by: &M,
        at: usize,
        columns: Vec<String>,
        included: Vec<String>,
    ) {
        let name = match self.engine {
            Engine::Postgres => Some(names::postgres(
                &self.tables[at].name,
                Some(&[borrowed(&columns), borrowed(&included)].concat().join("_")),
                "key",
                |name| self.index_name_taken(at, name),
            )),
            Engine::MySql => columns.first().map(|first| {
                names::mysql_index(first, |name| self.index_taken(&self.tables[at], name))
            }),
            Engine::Sqlite => None,
        };
        let made = self.named(by, at, NamedBy::Engine);

        self.push_constraint(
            at,
            ConstraintState {
                made,
                name,
                kind: KeyKind::Unique,
                columns,
                included,
                text: None,
            },
        );
    }

    /// A foreign key of the table `at`, under the name the engine gives it if
    /// it has none, and on MySQL the index it makes for the key unless one
    /// leads with its columns.
    pub(super) fn foreign_key(&mut self, by: &M, at: usize, key: DatabaseForeignKey) {
        let made = self.named(by, at, NamedBy::of(key.name.as_deref()));
        let state = &self.tables[at];
        let columns = borrowed(&key.columns);
        let generated = || match self.engine {
            Engine::Postgres => Some(names::postgres(
                &state.name,
                Some(&columns.join("_")),
                "fkey",
                |name| self.constraint_taken(at, name),
            )),
            Engine::MySql => Some(names::mysql_foreign_key(
                &state.name,
                state
                    .foreign_keys
                    .iter()
                    .filter_map(|own| own.key.name.as_deref()),
            )),
            Engine::Sqlite => None,
        };
        let index = columns
            .first()
            .filter(|_| self.engine == Engine::MySql && !self.leads(at, &columns))
            .map(|first| names::mysql_index(first, |name| self.index_taken(state, name)));
        let name = key.name.or_else(generated);
        let state = &mut self.tables[at];

        if let Some(index) = index {
            state.indexes.push(IndexState {
                made: made.clone(),
                index: DatabaseIndex::new(
                    index,
                    key.columns
                        .iter()
                        .cloned()
                        .map(DatabaseIndexPart::Column)
                        .collect(),
                ),
                source: Source::Implicit,
            });
        }

        state.foreign_keys.push(ForeignKeyState {
            made,
            key: DatabaseForeignKey { name, ..key },
        });
    }

    /// `by`'s mark on a key of the table `at`. When checking, the name of one
    /// the engine names depends on what the migrations don't tell of, so it
    /// isn't certain, and it may be one that is gone.
    pub(super) fn named(&mut self, by: &M, at: usize, named: NamedBy) -> Made<M> {
        let mut made = self.made(by);

        if self.mode == Mode::Check && named == NamedBy::Engine {
            made.doubt();
            self.tables[at]
                .graves
                .doubt(|name| matches!(name.space, Space::Constraint | Space::Index));
        }

        made
    }

    /// Whether PostgreSQL can't name the index of a constraint of the table
    /// `at` `name`: it looks at relations and constraints alike.
    pub(super) fn index_name_taken(&self, at: usize, name: &str) -> bool {
        self.relation_taken(self.tables[at].name(), name) || self.constraint_taken(at, name)
    }

    /// Whether `name` is a relation in the schema of `beside`: a table, an
    /// index, the index of a key, the sequence of a column, on PostgreSQL a
    /// composite type, or something SQL made that is no part of what is folded.
    pub(super) fn relation_taken(&self, beside: Name<'_>, name: &str) -> bool {
        self.tables
            .iter()
            .filter(|table| table.schema.as_deref() == beside.schema)
            .any(|table| {
                table.name == name
                    || self.index_taken(table, name)
                    || table.sequences().any(|own| own == name)
            })
            || self
                .types
                .iter()
                .filter(|own| self.engine == Engine::Postgres && own.is_composite())
                .any(|own| own.ty.name == name && own.ty.schema.as_deref() == beside.schema)
            || self.is_beside(Name { name, ..beside })
    }

    /// Names the sequence PostgreSQL makes for the column `column` of the
    /// table `at`, if it is a new `serial` or identity.
    pub(super) fn own_sequence(&mut self, at: usize, column: usize) {
        let table = &self.tables[at];
        let state = &table.columns[column];
        let supplied =
            state.value == Value::Sequence || state.column.supplied == Some(Supplied::Identity);

        if self.engine != Engine::Postgres || !supplied {
            return;
        }

        let name = names::postgres(&table.name, Some(&state.column.name), "seq", |name| {
            self.relation_taken(table.name(), name)
        });

        self.tables[at].columns[column].sequences.push(name);
    }

    /// Whether a constraint in the schema of the table `at` is named
    /// `name`, which is all PostgreSQL looks at for a foreign key.
    pub(super) fn constraint_taken(&self, at: usize, name: &str) -> bool {
        self.schema_tables(at).any(|table| {
            let constraints = table.constraints.iter().map(|c| c.name.as_deref());
            let keys = table.foreign_keys.iter().map(|own| own.key.name.as_deref());

            constraints.chain(keys).any(|taken| taken == Some(name))
        })
    }

    /// Whether an index or key of `table` is named `name`.
    pub(super) fn index_taken(&self, table: &TableState<M>, name: &str) -> bool {
        self.has_index(table, name) || self.has_unique(table, name)
    }

    /// The tables of the schema the table `at` is in.
    fn schema_tables(&self, at: usize) -> impl Iterator<Item = &TableState<M>> {
        let schema = &self.tables[at].schema;

        self.tables
            .iter()
            .filter(move |table| table.schema == *schema)
    }

    /// Whether a key or index of the table `at` starts with `columns`, as
    /// MySQL needs for a foreign key.
    pub(super) fn leads(&self, at: usize, columns: &[&str]) -> bool {
        self.key_columns(at)
            .iter()
            .any(|(key, _)| self.starts(key, columns))
    }

    /// Drops the indexes MySQL made for foreign keys of the table `at` that
    /// another key or index now serves.
    pub(super) fn retire_implicit(&mut self, at: usize) {
        let keys = self.key_columns(at);
        let retired: Vec<bool> = self.tables[at]
            .indexes
            .iter()
            .map(|index| {
                index.source.is_implicit()
                    && index.columns().is_some_and(|columns| {
                        keys.iter()
                            .any(|(key, implicit)| !implicit && self.starts(key, &columns))
                    })
            })
            .collect();
        let mut retired = retired.into_iter();

        self.tables[at]
            .indexes
            .retain(|_| !retired.next().unwrap_or(false));
    }

    /// The columns of each key and whole-column index of the table `at`,
    /// and whether it is an index MySQL made for a foreign key.
    fn key_columns(&self, at: usize) -> Vec<(Vec<&str>, bool)> {
        let state = &self.tables[at];
        let indexes = state
            .indexes
            .iter()
            .filter_map(|index| Some((index.columns()?, index.source.is_implicit())));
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

/// The foreign key a plan step writes.
pub(super) fn planned_key<M: Clone>(
    context: &super::Context<M>,
    key: &ForeignKey,
) -> DatabaseForeignKey {
    let references = key.references;
    let table = context.table_name(references.table);

    DatabaseForeignKey {
        schema: table.schema.map(str::to_owned),
        on_delete: match key.on_delete {
            ReferentialAction::NoAction => DatabaseReferentialAction::NoAction,
            ReferentialAction::Restrict => DatabaseReferentialAction::Restrict,
            ReferentialAction::Cascade => DatabaseReferentialAction::Cascade,
            ReferentialAction::SetNull => DatabaseReferentialAction::SetNull,
        },
        ..DatabaseForeignKey::new(
            key.columns
                .iter()
                .map(|&column| column.to_owned())
                .collect(),
            table.name,
            references.columns.iter().map(|&c| c.to_owned()).collect(),
        )
    }
}

pub(super) fn borrowed(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}
