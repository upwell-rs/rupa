//! The keys an engine names itself.

use rupa_core::schema::{ForeignKey, ReferentialAction};

use super::Mode;
use super::mysql::Numbered;
use super::names::{self, Name, Space};
use super::parts::{ConstraintState, ForeignKeyState, KeyKind, Made, TableState, Value};
use crate::{DatabaseForeignKey, DatabaseReferentialAction, Engine, Supplied};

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
        let generated = || match self.engine {
            Engine::Postgres => Some(names::postgres(
                &state.name,
                Some(&key.columns.join("_")),
                "fkey",
                |name| self.constraint_taken(at, name),
            )),
            Engine::MySql => {
                Some(Numbered::Foreign.next(&state.name, &mut state.highest(Numbered::Foreign)))
            }
            Engine::Sqlite => None,
        };
        let name = key.name.or_else(generated);

        if self.engine == Engine::MySql {
            self.implicit_index(by, at, &key.columns, None);
        }

        self.tables[at].foreign_keys.push(ForeignKeyState {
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

    /// Whether `name` is a relation in the schema of `beside`: a table, where
    /// indexes belong to a schema one of them or of a key, the sequence of a
    /// column, on PostgreSQL a composite type, or something SQL made that is no
    /// part of what is folded.
    pub(super) fn relation_taken(&self, beside: Name<'_>, name: &str) -> bool {
        self.tables
            .iter()
            .filter(|table| table.schema.as_deref() == beside.schema)
            .any(|table| {
                self.same(Space::Table, &table.name, name)
                    || (self.engine != Engine::MySql && self.index_taken(table, name))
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
