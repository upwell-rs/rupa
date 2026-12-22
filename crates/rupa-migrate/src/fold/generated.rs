//! The keys an engine names itself, the indexes MySQL makes for foreign keys,
//! and which key serves one.

use rupa_core::schema::{ForeignKey, ReferentialAction};

use super::Mode;
use super::indexes::IndexState;
use super::names::{self, Space};
use super::parts::{ConstraintState, KeyKind, Made, TableState};
use crate::{
    DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart, DatabaseReferentialAction, Engine,
};

impl<M: Clone> super::Context<M> {
    /// The primary key over `columns`. Only PostgreSQL gives it a name one
    /// can use.
    pub(super) fn primary_key(&mut self, by: &M, at: usize, columns: Vec<String>) {
        let name = (self.engine == Engine::Postgres).then(|| {
            names::postgres(&self.tables[at].name, None, "pkey", |name| {
                self.relation_taken(at, name) || self.constraint_taken(at, name)
            })
        });
        let made = self.generated(by, at);

        self.push_constraint(
            at,
            ConstraintState {
                made,
                name,
                kind: KeyKind::Primary,
                columns,
            },
        );
    }

    /// The unique constraint of a column declared `UNIQUE`, under the name
    /// the engine gives it. SQLite gives it none.
    pub(super) fn column_unique(&mut self, by: &M, at: usize, column: &str) {
        let name = match self.engine {
            Engine::Postgres => Some(names::postgres(
                &self.tables[at].name,
                Some(column),
                "key",
                |name| self.relation_taken(at, name) || self.constraint_taken(at, name),
            )),
            Engine::MySql => Some(names::mysql_index(column, |name| {
                self.index_taken(&self.tables[at], name)
            })),
            Engine::Sqlite => None,
        };

        let made = self.generated(by, at);

        self.push_constraint(
            at,
            ConstraintState {
                made,
                name,
                kind: KeyKind::Unique,
                columns: vec![column.to_owned()],
            },
        );
    }

    /// A foreign key of the table `at` under the name the engine gives it,
    /// and on MySQL the index it makes for the key unless one leads with its
    /// columns.
    pub(super) fn foreign_key(&mut self, by: &M, at: usize, key: &ForeignKey) {
        let state = &self.tables[at];
        let name = match self.engine {
            Engine::Postgres => Some(names::postgres(
                &state.name,
                Some(&key.columns.join("_")),
                "fkey",
                |name| self.constraint_taken(at, name),
            )),
            Engine::MySql => Some(names::mysql_foreign_key(
                &state.name,
                state
                    .foreign_keys
                    .iter()
                    .filter_map(|key| key.name.as_deref()),
            )),
            Engine::Sqlite => None,
        };
        let references = key.references;
        let columns = || key.columns.iter().map(|&column| column.to_owned());
        let index = key
            .columns
            .first()
            .filter(|_| self.engine == Engine::MySql && !self.leads(at, &key.columns))
            .map(|first| names::mysql_index(first, |name| self.index_taken(state, name)));
        let made = self.generated(by, at);
        let state = &mut self.tables[at];

        if let Some(index) = index {
            state.indexes.push(IndexState {
                made,
                index: DatabaseIndex::new(
                    index,
                    columns().map(DatabaseIndexPart::Column).collect(),
                ),
                planned: None,
            });
        }

        state.foreign_keys.push(DatabaseForeignKey {
            name,
            schema: references.table.schema.map(str::to_owned),
            on_delete: match key.on_delete {
                ReferentialAction::NoAction => DatabaseReferentialAction::NoAction,
                ReferentialAction::Restrict => DatabaseReferentialAction::Restrict,
                ReferentialAction::Cascade => DatabaseReferentialAction::Cascade,
                ReferentialAction::SetNull => DatabaseReferentialAction::SetNull,
            },
            ..DatabaseForeignKey::new(
                columns().collect(),
                references.table.name,
                references.columns.iter().map(|&c| c.to_owned()).collect(),
            )
        });
    }

    /// `by`'s mark on a key of the table `at` the engine names. When
    /// checking, the name depends on what the migrations don't tell of, so it
    /// isn't certain, and it may be one that is gone.
    fn generated(&mut self, by: &M, at: usize) -> Made<M> {
        let mut made = self.made(by);

        if self.mode == Mode::Check {
            made.doubt();
            self.tables[at]
                .graves
                .doubt(|name| matches!(name.space, Space::Constraint | Space::Index));
        }

        made
    }

    /// Whether `name` is a relation in the schema of the table `at`: a
    /// table, an index or the index of a key.
    fn relation_taken(&self, at: usize, name: &str) -> bool {
        self.schema_tables(at)
            .any(|table| table.name == name || self.index_taken(table, name))
    }

    /// Whether a constraint in the schema of the table `at` is named
    /// `name`, which is all PostgreSQL looks at for a foreign key.
    fn constraint_taken(&self, at: usize, name: &str) -> bool {
        self.schema_tables(at).any(|table| {
            let constraints = table.constraints.iter().map(|c| c.name.as_deref());
            let keys = table.foreign_keys.iter().map(|key| key.name.as_deref());

            constraints.chain(keys).any(|taken| taken == Some(name))
        })
    }

    /// Whether an index or key of `table` is named `name`.
    fn index_taken(&self, table: &TableState<M>, name: &str) -> bool {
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
                index.planned.is_none()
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
            .filter_map(|index| Some((index.columns()?, index.planned.is_none())));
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

fn borrowed(names: &[String]) -> Vec<&str> {
    names.iter().map(String::as_str).collect()
}
