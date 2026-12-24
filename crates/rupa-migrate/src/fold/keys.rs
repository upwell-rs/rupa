//! Steps on the constraints and comments of a table.

use rupa_core::dialect::DynDialect;
use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, Constraint};
use rupa_sql::{RenderError, SchemaError};

use super::generated::borrowed;
use super::names::{self, Name, Space};
use super::parts::{ConstraintState, ForeignKeyState, KeyKind, Made, Origin};
use super::state::Scope;
use super::{FoldErrorKind, spell};
use crate::Engine;

impl<M> ConstraintState<M> {
    /// Whether the constraint is named `name`.
    pub(super) fn is(&self, engine: Engine, name: &str) -> bool {
        self.name
            .as_deref()
            .is_some_and(|own| names::same(engine, Space::Constraint, own, name))
    }

    /// Whether it is a primary key or unique constraint named `name`, which
    /// is also the name of an index.
    pub(super) fn is_index(&self, engine: Engine, name: &str) -> bool {
        self.kind.is_indexed() && self.is(engine, name)
    }
}

impl<M> ForeignKeyState<M> {
    /// Whether the foreign key is named `name`.
    pub(super) fn is(&self, engine: Engine, name: &str) -> bool {
        self.key
            .name
            .as_deref()
            .is_some_and(|own| names::same(engine, Space::Constraint, own, name))
    }
}

impl<M: Clone> super::Context<M> {
    pub(super) fn add_constraint(
        &mut self,
        by: &M,
        table: TableRef,
        constraint: &Constraint,
    ) -> Result<(), FoldErrorKind<M>> {
        let state = self.constraint_state(by, table, constraint)?;
        let table = self.table_name(table);
        let Some(at) = self.table(table)? else {
            return Ok(());
        };

        self.fresh_constraint(at, constraint.name(), &state)?;

        if let Constraint::Unique(unique) = constraint {
            for column in &unique.columns {
                self.column(at, column.name)?;

                if let Some(ty) = self.unbounded(at, column) {
                    return Err(RenderError::from(SchemaError::Unindexable {
                        column: column.name,
                        ty,
                        dialect: self.engine.dialect(),
                    })
                    .into());
                }
            }
        }

        self.push_constraint(at, state);
        self.retire_implicit(at);

        Ok(())
    }

    /// Refuses the constraint `state` of the table `at` while a certain
    /// step's one, or for a key its index, is named `name`.
    pub(super) fn fresh_constraint(
        &self,
        at: usize,
        name: &str,
        state: &ConstraintState<M>,
    ) -> Result<(), FoldErrorKind<M>> {
        let table = &self.tables[at];
        let columns = borrowed(&state.columns);
        let index = self
            .index_scope(table.name(), Some(at), name)
            .filter(|_| state.kind.is_indexed())
            .and_then(|(scope, name)| self.index_made(scope, name, &columns));

        self.fresh(
            index.or_else(|| self.constraint_made(at, name, Some(state.kind))),
            Scope::Table(at),
            Name::member(Space::Constraint, name),
        )
    }

    /// Who made the constraint that keeps a new one of `kind`, `None` for a
    /// foreign key, from the name `name` in the table `at`. PostgreSQL alone
    /// names all kinds together.
    pub(super) fn constraint_made(
        &self,
        at: usize,
        name: &str,
        kind: Option<KeyKind>,
    ) -> Option<&Made<M>> {
        let table = &self.tables[at];
        let postgres = self.engine == Engine::Postgres;
        let among = postgres || (self.engine == Engine::MySql && kind.is_none());
        let own = table
            .constraints
            .iter()
            .filter(|own| postgres || Some(own.kind) == kind)
            .find(|own| own.is(self.engine, name))
            .map(|own| &own.made);
        let foreign = table
            .foreign_keys
            .iter()
            .filter(|_| among)
            .find(|own| own.is(self.engine, name))
            .map(|own| &own.made);

        own.or(foreign)
    }

    /// Drops constraint `name`: on PostgreSQL whatever its kind, a foreign
    /// key too, and on MySQL a unique one as the index it is there.
    pub(super) fn drop_constraint(
        &mut self,
        by: &M,
        table: Name<'_>,
        name: &str,
        kind: KeyKind,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return Ok(());
        };
        let engine = self.engine;
        let postgres = engine == Engine::Postgres;
        let scope = Scope::Table(at);
        let member = Name::member(self.constraint_space(kind), name);

        if member.space == Space::Index {
            return self.drop_key(by, scope, member);
        }

        let state = &mut self.tables[at];
        let found = state.constraints.len() + state.foreign_keys.len();
        let exclusion = state
            .constraints
            .iter()
            .any(|own| own.kind == KeyKind::Exclusion && own.is(engine, name));

        if exclusion {
            state.indexes.retain(|index| !index.is(engine, name));
        }

        state
            .constraints
            .retain(|own| !(own.is(engine, name) && (postgres || own.kind == kind)));
        state
            .foreign_keys
            .retain(|own| !(postgres && own.key.name.as_deref() == Some(name)));

        let dropped = state.constraints.len() + state.foreign_keys.len() < found;

        if self
            .resolve(dropped.then_some(()), scope, member)?
            .is_some()
        {
            self.bury(scope, member, self.end(by, None));
        }

        Ok(())
    }

    pub(super) fn comment_table(
        &mut self,
        table: Name<'_>,
        comment: Option<&str>,
    ) -> Result<(), FoldErrorKind<M>> {
        if let Some(at) = self.table(table)? {
            self.tables[at].comment = spell::comment(self.engine, comment);
        }

        Ok(())
    }

    /// Sets a column's comment. MySQL restates the whole column from `def`.
    pub(super) fn comment_column(
        &mut self,
        by: &M,
        table: Name<'_>,
        def: &ColumnDef,
    ) -> Result<(), FoldErrorKind<M>> {
        let Some(at) = self.table(table)? else {
            return self.stray_column(by, table, def);
        };
        let Some(position) = self.column(at, def.name)? else {
            return self.known_column(by, at, def);
        };
        let keyed = self.tables[at]
            .primary_key()
            .iter()
            .any(|key| self.same(Space::Column, key, def.name));
        let restated = if self.engine == Engine::MySql {
            Some(self.described(def)?)
        } else {
            None
        };
        let state = &mut self.tables[at].columns[position];

        match restated {
            Some((mut column, uses)) => {
                column.nullable &= !keyed;
                state.column = column;
                state.uses = uses;
                state.origin = Origin::Step;
            }
            None => state.column.comment = spell::comment(self.engine, def.comment),
        }

        Ok(())
    }

    /// `constraint` of `table` with the columns it names.
    pub(super) fn constraint_state(
        &self,
        by: &M,
        table: TableRef,
        constraint: &Constraint,
    ) -> Result<ConstraintState<M>, FoldErrorKind<M>> {
        let (text, columns) = match constraint {
            Constraint::Unique(unique) => (None, unique.columns.iter().map(|c| c.name).collect()),
            Constraint::Check(check) => {
                let (text, columns) = rupa_sql::ddl::expression_text(
                    check.name,
                    table,
                    &check.condition,
                    &DynDialect::new(self.engine.dialect()),
                )?;

                (Some(text), columns)
            }
        };

        Ok(ConstraintState {
            made: self.made(by),
            name: Some(constraint.name().to_owned()),
            kind: constraint.kind().into(),
            columns: columns.into_iter().map(str::to_owned).collect(),
            included: Vec::new(),
            text,
        })
    }

    /// Adds `state` to the table `at`, in place of what had its name.
    pub(super) fn push_constraint(&mut self, at: usize, state: ConstraintState<M>) {
        let engine = self.engine;

        if let Some(name) = &state.name {
            if state.kind.is_indexed() && engine != Engine::Sqlite {
                let schema = self.tables[at].schema.clone();
                let index = Name {
                    space: Space::Index,
                    schema: schema.as_deref(),
                    name,
                };

                self.forget_index(Scope::Table(at), index);
            }

            self.tables[at].constraints.retain(|own| {
                !own.is(engine, name) || (engine != Engine::Postgres && own.kind != state.kind)
            });
            self.unbury(
                Scope::Table(at),
                Name::member(self.constraint_space(state.kind), name),
            );
        }

        self.tables[at].constraints.push(state);
    }

    /// The space of the name of a constraint of `kind`.
    pub(super) fn constraint_space(&self, kind: KeyKind) -> Space {
        if self.engine == Engine::MySql && kind.is_indexed() {
            Space::Index
        } else {
            Space::Constraint
        }
    }
}
