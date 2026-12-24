//! The clauses every engine writes alike.

use super::change::{DataType, NewColumn, NewKey, References, Rule, Timing};
use super::cursor::{Cursor, Read, Unread};
use crate::DatabaseReferentialAction;
use crate::fold::names::Qualified;
use crate::fold::parts::Value;

impl NewKey {
    pub(super) fn new(name: Option<String>, rule: Rule) -> Self {
        Self {
            name,
            columns: Vec::new(),
            included: Vec::new(),
            rule,
            timing: Timing::default(),
        }
    }
}

impl NewColumn {
    /// The column `name` of the type `ty`, which SQL says nothing else of.
    pub(super) const fn new(name: String, ty: DataType) -> Self {
        Self {
            name,
            ty,
            nullable: true,
            supplied: None,
            value: Value::Unsaid,
            comment: None,
            docs: None,
        }
    }
}

impl NewColumn {
    /// Puts the docs `above` the statement before the column's own.
    pub(super) fn document_above(&mut self, above: String) {
        self.docs = Some(match self.docs.take() {
            Some(beside) => format!("{above}\n{beside}"),
            None => above,
        });
    }
}

impl References {
    /// The columns `columns` of `table`, which a change of them leaves alone.
    pub(super) const fn new(table: Qualified, columns: Vec<String>) -> Self {
        Self {
            table,
            columns,
            on_delete: DatabaseReferentialAction::NoAction,
            on_update: DatabaseReferentialAction::NoAction,
            index: None,
        }
    }
}

impl Cursor<'_> {
    /// `name, name` in parentheses, each name as `read` takes it.
    pub(super) fn list(&mut self, read: impl Fn(&mut Self) -> Read<String>) -> Read<Vec<String>> {
        self.parens()?
            .items()?
            .into_iter()
            .map(|mut item| {
                let name = read(&mut item)?;

                item.finish()?;

                Ok(name)
            })
            .collect()
    }

    /// The expression of `[GENERATED ALWAYS] AS (expression) [VIRTUAL |
    /// STORED]`, if a generated column's comes next.
    pub(super) fn computed(&mut self) -> Read<Option<Value>> {
        if !self.is(&["GENERATED", "ALWAYS"]) && !self.is(&["AS"]) {
            return Ok(None);
        }

        self.eat(&["GENERATED", "ALWAYS"]);
        self.expect(&["AS"])?;

        let expression = self.parens()?.rest().to_owned();

        self.eat_any(&["VIRTUAL", "STORED"]);

        Ok(Some(Value::Expression(expression)))
    }

    /// What follows the table and columns a foreign key references.
    pub(super) fn actions(&mut self, references: &mut References) -> Read<()> {
        loop {
            if self.eat(&["MATCH"]) {
                self.next()?;
            } else if self.eat(&["ON", "DELETE"]) {
                references.on_delete = self.action()?;
            } else if self.eat(&["ON", "UPDATE"]) {
                references.on_update = self.action()?;
            } else {
                return Ok(());
            }
        }
    }

    /// What a change does to a row that references it.
    pub(super) fn action(&mut self) -> Read<DatabaseReferentialAction> {
        let action = if self.eat(&["NO", "ACTION"]) {
            DatabaseReferentialAction::NoAction
        } else if self.eat(&["RESTRICT"]) {
            DatabaseReferentialAction::Restrict
        } else if self.eat(&["CASCADE"]) {
            DatabaseReferentialAction::Cascade
        } else if self.eat(&["SET", "NULL"]) {
            DatabaseReferentialAction::SetNull
        } else if self.eat(&["SET", "DEFAULT"]) {
            DatabaseReferentialAction::SetDefault
        } else {
            return Err(Unread);
        };

        self.skip_parens()?;

        Ok(action)
    }
}
