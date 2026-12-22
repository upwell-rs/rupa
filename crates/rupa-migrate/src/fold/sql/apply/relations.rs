//! Names that may not be a table's, comments, and what drops more than it
//! names.

use crate::fold::names::{Name, Qualified, Space};
use crate::fold::parts::{TypeBody, Value};
use crate::fold::sql::change::{Aside, Commented, NewName, Rename};
use crate::fold::{Context, FoldErrorKind, Mode};

impl<M: Clone> Context<M> {
    /// `name` as SQL names a table, a view, a sequence or an index on one of
    /// them: whether it is one the schema doesn't hold.
    pub(super) fn is_aside(&self, name: Name<'_>) -> bool {
        let asides = &self.reader.asides;

        asides.is_temporary(name)
            || (self.find_table(name).is_none() && asides.is_relation(self.engine, name))
    }

    /// Whether SQL made a relation `name` that isn't a table.
    pub(in crate::fold) fn is_beside(&self, name: Name<'_>) -> bool {
        self.reader.asides.has(self.engine, name)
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

    pub(super) fn rename_aside(&mut self, renamed: &Rename) {
        let name = self.canonical(renamed.name.table());
        let to = Qualified::from(self.renamed(name, &renamed.to));

        self.reader.asides.forget(self.engine, name);
        self.reader.asides.add(to, Aside::Relation);
    }

    pub(super) fn sql_comment(
        &mut self,
        on: &Commented,
        text: Option<&str>,
    ) -> Result<(), FoldErrorKind<M>> {
        let text = text.map(str::to_owned);

        match on {
            Commented::Table(table) => {
                let name = self.canonical(table.table());

                if !self.is_aside(name)
                    && let Some(at) = self.table(name)?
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
        let table = self.canonical(of.table());

        if self.is_aside(table) {
            return Ok(());
        }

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

    /// Something named one of `names` goes with whatever names it. A default,
    /// a computed column or an index can.
    pub(super) fn sql_drop_named(&mut self, names: &[String]) -> Result<(), FoldErrorKind<M>> {
        let named = |text: &str| {
            let text = text.to_lowercase();

            names.iter().any(|name| text.contains(&name.to_lowercase()))
        };
        let values = self.tables.iter().flat_map(|table| {
            table
                .columns
                .iter()
                .filter_map(|column| match &column.value {
                    Value::Expression(text) => Some(text.as_str()),
                    _ => None,
                })
        });
        let reached = values
            .chain(
                self.tables
                    .iter()
                    .flat_map(|table| &table.indexes)
                    .flat_map(|index| index.expressions()),
            )
            .any(named);

        if reached || self.mode == Mode::Check {
            self.unreadable()
        } else {
            Ok(())
        }
    }

    /// The schemas `schemas` go or are renamed, with all they hold.
    pub(super) fn sql_schemas(&mut self, schemas: &[String]) -> Result<(), FoldErrorKind<M>> {
        let hit = |schema: Option<&str>| {
            schemas.iter().any(|own| {
                let own = Name {
                    space: Space::Table,
                    schema: Some(own),
                    name: "",
                };

                self.canonical(own).schema == schema
            })
        };
        let holding = self.tables.iter().any(|table| hit(table.schema.as_deref()))
            || self.types.iter().any(|ty| hit(ty.ty.schema.as_deref()));

        if holding || self.mode == Mode::Check {
            self.unreadable()
        } else {
            Ok(())
        }
    }
}
