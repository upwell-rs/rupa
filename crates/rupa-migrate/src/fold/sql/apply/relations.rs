//! Relations that aren't tables of the schema, which SQL and steps may name
//! where a table goes, and comments.

use rupa_core::ir::TableRef;
use rupa_core::schema::SchemaOp;

use crate::Engine;
use crate::fold::names::{self, Name, Qualified, Space};
use crate::fold::parts::TypeBody;
use crate::fold::sql::asides::TEMPORARY;
use crate::fold::sql::change::{Commented, Drop, NewName, Rename};
use crate::fold::sql::reader::Former;
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind, Mode};

impl<M: Clone> Context<M> {
    /// The name something that isn't a table of the schema is kept by, given
    /// `name` as it is written: without a schema it is a temporary relation's
    /// if one has it, and that hides any other.
    pub(super) fn kept<'n>(&self, name: Name<'n>) -> Name<'n> {
        let temporary = Name {
            schema: Some(TEMPORARY),
            space: Space::Table,
            ..name
        };

        if name.schema.is_none() && self.reader.asides.has(self.engine, temporary) {
            temporary
        } else {
            self.canonical(Name {
                space: Space::Table,
                ..name
            })
        }
    }

    /// `name` as it is written where a table, a view, a sequence or an index
    /// on one of them goes: whether it is one the schema doesn't hold.
    pub(super) fn is_aside(&self, name: Name<'_>) -> bool {
        let name = self.kept(name);

        name.schema == Some(TEMPORARY)
            || !self.is_held(name)
                && self.relations().any(|own| {
                    own.is(self.engine, name)
                        || (self.mode == Mode::Check && own.may_be(self.engine, name))
                })
    }

    /// Whether `name` is a table or an index of one.
    fn is_held(&self, name: Name<'_>) -> bool {
        self.find_table(name).is_some()
            || self.is_index(Name {
                space: Space::Index,
                ..name
            })
    }

    /// Every relation that isn't a table or an index of one.
    fn relations(&self) -> impl Iterator<Item = Name<'_>> {
        let owned = self.tables.iter().flat_map(|table| {
            table.sequences().map(|name| Name {
                name,
                ..table.name()
            })
        });

        self.reader.asides.names().chain(owned)
    }

    /// Whether SQL made a relation `name`, as it is kept, that no table owns.
    pub(in crate::fold) fn is_beside(&self, name: Name<'_>) -> bool {
        self.reader.asides.has(self.engine, name)
    }

    /// Whether `IF NOT EXISTS` passes over a new relation `name` in the schema
    /// of `beside`, since another has its name. A view may have gone along with
    /// something else, so what one passes over can't be read. When checking
    /// any other may be gone too, so that nothing is passed over for it.
    pub(super) fn is_passed_over(
        &mut self,
        beside: Name<'_>,
        name: &str,
    ) -> Result<bool, FoldErrorKind<M>> {
        if self.is_beside(Name { name, ..beside }) {
            return self.unreadable().map(|()| true);
        }

        Ok(self.engine == Engine::Postgres
            && self.mode == Mode::Fold
            && self.relation_taken(beside, name))
    }

    /// Keeps the relation `created`, unless a table certainly has its name:
    /// then the database made none.
    pub(super) fn create_aside(&mut self, created: &Qualified) {
        let name = self.canonical(created.table());

        self.unbury(Scope::Database, name);
        self.give_up(name);

        if !self.relation_taken(name, name.name) {
            self.reader.asides.add(name.into(), None);
        }
    }

    /// Forgets the table and the index `name` where they aren't certain, since
    /// a relation that isn't one of them has the name now.
    fn give_up(&mut self, name: Name<'_>) {
        let scope = Scope::Indexes("");
        let index = Name {
            space: Space::Index,
            ..name
        };
        let epoch = self.epoch;

        if let Some(at) = self.find_table(name)
            && !self.tables[at].made.certain(epoch)
        {
            self.tables.remove(at);
            self.bury(Scope::Database, name, None);
        }

        if self
            .index_made(scope, index, &[])
            .is_some_and(|made| !made.certain(epoch))
        {
            self.forget_index(scope, index);
            self.bury(scope, index, None);
        }
    }

    /// Forgets the relation `name`, as it is kept, which is gone or is a
    /// table now.
    pub(in crate::fold) fn forget_aside(&mut self, name: Name<'_>) {
        self.reader.asides.forget(self.engine, name);

        for table in &mut self.tables {
            if table.schema.as_deref() == name.schema {
                for column in &mut table.columns {
                    column.sequences.retain(|own| own != name.name);
                }
            }
        }
    }

    /// Forgets the relation `name`, as it is written.
    pub(super) fn drop_aside(&mut self, name: Name<'_>) {
        self.forget_aside(self.kept(name));
    }

    /// Forgets the relations `dropped` names.
    pub(super) fn drop_asides(&mut self, dropped: &Drop) {
        for name in &dropped.names {
            self.drop_aside(name.table());
        }
    }

    /// Forgets the temporary relation `name`, as it is written, if it is one.
    pub(super) fn drop_temporary(&mut self, name: Name<'_>) -> bool {
        let name = self.kept(name);
        let found = name.schema == Some(TEMPORARY);

        if found {
            self.forget_aside(name);
        }

        found
    }

    /// The new name `to` gives what is called `name`.
    pub(super) fn renamed<'n>(&self, name: Name<'n>, to: &'n NewName) -> Name<'n> {
        self.canonical(match to {
            NewName::Name(to) => Name { name: to, ..name },
            NewName::Schema(schema) => Name {
                schema: Some(schema),
                ..name
            },
        })
    }

    /// Whether no relation has the name `name`, as it is written for one that
    /// isn't a table. When checking there may always be one.
    pub(super) fn is_missing(&self, name: Name<'_>) -> bool {
        let name = self.kept(name);

        self.mode == Mode::Fold && !self.relations().any(|own| own.is(self.engine, name))
    }

    pub(super) fn sql_rename_aside(&mut self, renamed: &Rename) -> Result<(), FoldErrorKind<M>> {
        let name = renamed.name.table();

        if renamed.if_exists && self.is_missing(name) {
            return Ok(());
        }

        self.rename_known_aside(name, &renamed.to)
    }

    /// Renames or moves a relation that isn't a table, refusing one that is
    /// missing.
    pub(super) fn rename_known_aside(
        &mut self,
        name: Name<'_>,
        to: &NewName,
    ) -> Result<(), FoldErrorKind<M>> {
        if self.is_missing(name) {
            return self
                .resolve(None::<()>, Scope::Database, self.kept(name))
                .map(drop);
        }

        self.rename_aside(name, to);

        Ok(())
    }

    /// Renames or moves a relation that isn't a table, also one no step made.
    fn rename_aside(&mut self, name: Name<'_>, to: &NewName) {
        let name = self.kept(name);
        let renamed = Qualified::from(self.renamed(name, to));
        let owned = self
            .tables
            .iter_mut()
            .filter(|table| table.schema.as_deref() == name.schema)
            .flat_map(|table| &mut table.columns)
            .flat_map(|column| &mut column.sequences)
            .find(|own| *own == name.name);

        self.reader.former.push(Former::of(name.name, to));

        let known = if let Some(own) = owned {
            own.clone_from(&renamed.name);
            true
        } else if self.is_beside(name) {
            self.reader.asides.rename(self.engine, name, &renamed);
            true
        } else {
            false
        };

        self.unbury(Scope::Database, renamed.table());
        self.give_up(renamed.table());

        if !known {
            self.reader.asides.add(renamed, None);
        }
    }

    /// Keeps an index on `table`, as it is written, which the schema doesn't
    /// hold: under `name`, or else the one PostgreSQL makes of `label`.
    pub(super) fn index_aside(&mut self, table: Name<'_>, name: Option<&str>, label: &str) {
        let table = self.kept(table);
        let name = name.map_or_else(
            || {
                names::postgres(table.name, Some(label), "idx", |name| {
                    self.relation_taken(table, name)
                })
            },
            str::to_owned,
        );

        self.reader.asides.add(
            Qualified {
                schema: table.schema.map(str::to_owned),
                name,
            },
            Some(table.name),
        );
    }

    /// Takes the step `op` if it is on something SQL made that isn't a table,
    /// which leaves the schema as it is.
    pub(in crate::fold) fn step_aside(&mut self, op: &SchemaOp) -> bool {
        if self.engine != Engine::Postgres {
            return false;
        }

        let table: TableRef = match op {
            SchemaOp::DropTable(table) => return self.drop_temporary((*table).into()),
            SchemaOp::CreateIndex(index) => index.table,
            SchemaOp::DropIndex { table, name } => {
                let index = Name {
                    name,
                    ..(*table).into()
                };
                let found = self.is_aside(index);

                if found {
                    self.drop_aside(index);
                }

                return found;
            }
            SchemaOp::RenameTable { table, .. }
            | SchemaOp::AddColumn { table, .. }
            | SchemaOp::DropColumn { table, .. }
            | SchemaOp::RenameColumn { table, .. }
            | SchemaOp::AddConstraint { table, .. }
            | SchemaOp::DropConstraint { table, .. }
            | SchemaOp::CommentTable { table, .. }
            | SchemaOp::CommentColumn { table, .. } => *table,
            _ => return false,
        };
        let table = Name::from(table);

        if !self.is_aside(table) {
            return false;
        }

        match op {
            SchemaOp::CreateIndex(index) => self.index_aside(table, Some(index.name), ""),
            SchemaOp::RenameTable { to, .. } => {
                self.rename_aside(table, &NewName::Name((*to).to_owned()));
            }
            _ => {}
        }

        true
    }

    pub(super) fn sql_comment(
        &mut self,
        on: &Commented,
        text: Option<&str>,
    ) -> Result<(), FoldErrorKind<M>> {
        let text = text.map(str::to_owned);

        match on {
            Commented::Table(table) => {
                if !self.is_aside(table.table())
                    && let Some(at) = self.table(self.canonical(table.table()))?
                {
                    self.tables[at].comment = text;
                }
            }
            Commented::Type(ty) => {
                if let Some(at) = self.ty(self.canonical(ty.ty()))? {
                    self.types[at].comment = text;
                }
            }
            Commented::Column { of, name } => self.comment_member(of, name, text)?,
        }

        Ok(())
    }

    /// Comments on the column or field `name` of the table or composite type
    /// `of`.
    fn comment_member(
        &mut self,
        of: &Qualified,
        name: &str,
        text: Option<String>,
    ) -> Result<(), FoldErrorKind<M>> {
        if self.is_aside(of.table()) {
            return Ok(());
        }

        let table = self.canonical(of.table());
        let ty = self
            .find_type(self.canonical(of.ty()))
            .filter(|_| self.find_table(table).is_none());

        if let Some(at) = ty {
            if let Some(field) = self.used_member(at, name)?
                && let TypeBody::Composite(fields) = &mut self.types[at].body
            {
                fields[field].column.comment = text;
            }

            return Ok(());
        }

        if let Some(at) = self.table(table)?
            && let Some(column) = self.column(at, name)?
        {
            self.tables[at].columns[column].column.comment = text;
        }

        Ok(())
    }
}
