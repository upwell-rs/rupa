//! Relations that aren't tables of the schema, which SQL and steps may name
//! where a table goes, and comments.

use rupa_core::ir::TableRef;
use rupa_core::schema::SchemaOp;

use crate::fold::names::{self, Name, Qualified, Space};
use crate::fold::parts::{Made, TypeBody};
use crate::fold::sql::change::{Commented, NewName};
use crate::fold::sql::lifetime::TEMPORARY;
use crate::fold::sql::named::Missing;
use crate::fold::sql::objects::{Key, Kind, Links, Object};
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind, Mode};
use crate::{Engine, ObjectKind};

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

        if name.schema.is_none() && self.is_beside(temporary) {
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

        name.schema == Some(TEMPORARY) || (!self.is_held(name) && self.is_relation(name))
    }

    /// Whether `name`, as it is kept, is a relation that isn't a table. When
    /// checking, it may be one of another spelling.
    pub(super) fn is_relation(&self, name: Name<'_>) -> bool {
        self.relations().any(|own| {
            own.is(self.engine, name) || (self.mode == Mode::Check && own.may_be(self.engine, name))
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

        self.reader.objects.relations().chain(owned)
    }

    /// Whether SQL made a relation `name`, as it is kept, that no table owns.
    pub(in crate::fold) fn is_beside(&self, name: Name<'_>) -> bool {
        self.reader.objects.relation(self.engine, name).is_some()
    }

    /// Forgets the relation `name`, as it is kept, which is gone or is a
    /// table now.
    pub(in crate::fold) fn forget_aside(&mut self, name: Name<'_>) {
        self.reader.objects.forget(self.engine, name);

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

    /// Forgets the temporary relation `name`, as it is written, if it is one.
    pub(super) fn drop_temporary(&mut self, by: &M, name: Name<'_>) -> bool {
        let name = self.kept(name);
        let found = name.schema == Some(TEMPORARY);

        if found {
            self.forget_aside(name);
            self.drop_triggers(by, name);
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

    /// Whether a statement on the relation `name`, as it is kept, may have
    /// passed over it, given whether it says `IF EXISTS`: when checking, only
    /// what a certain step made is surely there.
    pub(super) fn may_skip(&self, if_exists: Missing, name: Name<'_>) -> bool {
        let certain = |made: &Made<M>| made.certain(self.epoch);
        let table = self.find_table(name).map(|at| &self.tables[at].made);
        let index = self.index_made(
            Scope::Indexes(""),
            Name {
                space: Space::Index,
                ..name
            },
            &[],
        );
        let beside = self
            .reader
            .objects
            .relation(self.engine, name)
            .map(|own| &own.made);
        let owned = self
            .tables
            .iter()
            .filter(|table| table.schema.as_deref() == name.schema)
            .flat_map(|table| &table.columns)
            .find(|column| column.sequences.iter().any(|own| own == name.name))
            .map(|column| &column.made);

        if_exists == Missing::Pass
            && self.mode == Mode::Check
            && ![table, index, beside, owned]
                .into_iter()
                .flatten()
                .any(certain)
    }

    /// Keeps an index on `table`, as it is written, which the schema doesn't
    /// hold: under `name`, or else the one PostgreSQL makes of `label`.
    pub(super) fn index_aside(&mut self, by: &M, table: Name<'_>, name: Option<&str>, label: &str) {
        let table = self.kept(table);
        let name = name.map_or_else(
            || {
                names::postgres(table.name, Some(label), "idx", |name| {
                    self.relation_taken(table, name)
                })
            },
            str::to_owned,
        );

        let key = Key {
            on: Some(table.into()),
            ..Key::new(
                Kind::Index,
                Qualified {
                    schema: table.schema.map(str::to_owned),
                    name,
                },
            )
        };
        let made = self.made(by);

        self.reader
            .objects
            .living
            .push(Object::new(made, key, Links::new()));
    }

    /// Takes the step `op` if it is on something SQL made that isn't a table,
    /// which leaves the schema as it is.
    pub(in crate::fold) fn step_aside(
        &mut self,
        by: &M,
        op: &SchemaOp,
    ) -> Result<bool, FoldErrorKind<M>> {
        let table: TableRef = match op {
            SchemaOp::DropTable(table) => return Ok(self.drop_temporary(by, (*table).into())),
            SchemaOp::CreateIndex(index) => index.table,
            SchemaOp::DropIndex { table, .. } if self.engine == Engine::MySql => *table,
            SchemaOp::DropIndex { table, name } => {
                let index = Name {
                    name,
                    ..(*table).into()
                };
                let found = self.is_aside(index);

                if found {
                    self.drop_aside(index);
                }

                return Ok(found);
            }
            SchemaOp::RenameTable { table, .. }
            | SchemaOp::AddColumn { table, .. }
            | SchemaOp::DropColumn { table, .. }
            | SchemaOp::RenameColumn { table, .. }
            | SchemaOp::AddConstraint { table, .. }
            | SchemaOp::DropConstraint { table, .. }
            | SchemaOp::CommentTable { table, .. }
            | SchemaOp::CommentColumn { table, .. } => *table,
            _ => return Ok(false),
        };
        let table = Name::from(table);

        if !self.is_aside(table) {
            return Ok(false);
        }

        match op {
            SchemaOp::CreateIndex(index) if self.engine != Engine::MySql => {
                self.index_aside(by, table, Some(index.name), "")
            }
            SchemaOp::RenameTable { to, .. } => {
                let to = NewName::Name((*to).to_owned());

                self.rename_relation(
                    by,
                    table,
                    Kind::Object(ObjectKind::View),
                    &to,
                    Missing::Refuse,
                )?;
            }
            _ => {}
        }

        Ok(true)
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
