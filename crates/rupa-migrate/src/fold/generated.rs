//! The keys an engine names itself, and the indexes MySQL makes for foreign
//! keys.

use rupa_core::schema::{ConstraintKind, ForeignKey, ReferentialAction};

use super::indexes::IndexState;
use super::names::{self, Space};
use super::state::{ConstraintState, Made, TableState};
use crate::{
    DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart, DatabaseReferentialAction, Engine,
};

impl<M: Clone> super::Context<M> {
    /// The unique constraint of a column declared `UNIQUE`, under the name
    /// the engine gives it. SQLite gives it none.
    pub(super) fn column_unique(&mut self, by: &M, at: usize, column: &str) {
        let name = match self.engine {
            Engine::Postgres => Some(names::postgres(
                &self.tables[at].name,
                column,
                "key",
                |name| self.relation_taken(at, name) || self.constraint_taken(at, name),
            )),
            Engine::MySql => Some(names::mysql_index(column, |name| {
                self.index_taken(&self.tables[at], name)
            })),
            Engine::Sqlite => None,
        };

        self.push_constraint(
            at,
            ConstraintState {
                made: self.generated(by),
                name,
                kind: ConstraintKind::Unique,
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
                &key.columns.join("_"),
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
        let made = self.generated(by);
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

    /// `by`'s mark on what the engine names. After a step rupa can't read,
    /// the name depends on what that step made, so it isn't certain.
    fn generated(&self, by: &M) -> Made<M> {
        let mut made = self.made(by);

        if self.epoch > 0 {
            made.doubt();
        }

        made
    }

    /// Whether `name` is a relation in the schema of the table `at`: a
    /// table, an index or the index of a unique constraint.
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

    /// Whether an index or unique constraint of `table` is named `name`.
    fn index_taken(&self, table: &TableState<M>, name: &str) -> bool {
        table
            .indexes
            .iter()
            .any(|index| self.same(Space::Index, &index.index.name, name))
            || table
                .constraints
                .iter()
                .any(|constraint| constraint.is_unique(self.engine, name))
    }

    /// The tables of the schema the table `at` is in.
    fn schema_tables(&self, at: usize) -> impl Iterator<Item = &TableState<M>> {
        let schema = &self.tables[at].schema;

        self.tables
            .iter()
            .filter(move |table| table.schema == *schema)
    }
}
