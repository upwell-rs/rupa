//! Types and domains.

use sqlparser::tokenizer::Token;

use super::alter::Pass;
use crate::fold::names::Qualified;
use crate::fold::sql::change::{
    Change, DomainConstraint, FieldEdit, NewBody, NewColumn, NewPlace, NewType, TypeEdit,
};
use crate::fold::sql::cursor::{Cursor, Read};

impl FieldEdit {
    /// When PostgreSQL makes the change, whatever the order written.
    fn pass(&self) -> Pass {
        match self {
            Self::Drop { .. } => Pass::Drop,
            Self::Type(_) => Pass::Type,
            Self::Add(_) => Pass::AddColumn,
        }
    }
}

impl Cursor<'_> {
    /// What follows `CREATE TYPE`.
    pub(super) fn create_type(mut self) -> Read<Change> {
        let docs = self.statement.above(0);
        let name = self.name()?;
        let body = if self.eat(&["AS", "ENUM"]) {
            let labels = self.parens()?.items()?.into_iter().map(|mut item| {
                let label = item.string()?;

                item.finish()?;

                Ok(label)
            });

            NewBody::Enum(labels.collect::<Read<_>>()?)
        } else if self.eat(&["AS"]) && self.peek() == Some(&Token::LParen) {
            let fields = self.parens()?.items()?.into_iter().map(|mut item| {
                let docs = item.statement.around(item.at, item.end);
                let field = item.field()?;

                item.finish()?;

                Ok(NewColumn { docs, ..field })
            });

            NewBody::Composite(fields.collect::<Read<_>>()?)
        } else {
            return Ok(Change::CreateType(NewType {
                name,
                body: NewBody::Other,
                docs,
            }));
        };

        self.finish()?;

        Ok(Change::CreateType(NewType { name, body, docs }))
    }

    /// What follows `CREATE DOMAIN`.
    pub(super) fn create_domain(mut self) -> Read<Change> {
        let docs = self.statement.above(0);
        let name = self.name()?;
        let (base, not_null) = self.domain(name.name.clone())?;

        Ok(Change::CreateType(NewType {
            name,
            body: NewBody::Domain { base, not_null },
            docs,
        }))
    }

    /// The name of a type or domain to alter, and its new one if that is
    /// what changes.
    fn renamed_type(&mut self) -> Read<(Qualified, Option<TypeEdit>)> {
        let name = self.name()?;
        let rename = self.new_name()?.map(TypeEdit::Rename);

        Ok((name, rename))
    }

    /// What follows `ALTER TYPE`. Whatever the order written, PostgreSQL drops
    /// fields first, then changes types, then adds.
    pub(super) fn alter_type(mut self) -> Read<Change> {
        let (name, rename) = self.renamed_type()?;

        if let Some(change) = rename {
            return Ok(Change::AlterType { name, change });
        }

        if self.is(&["OWNER", "TO"]) || self.is(&["SET"]) {
            return Ok(Change::Nothing);
        }

        let change = if self.eat(&["ADD", "VALUE"]) {
            let if_not_exists = self.eat(&["IF", "NOT", "EXISTS"]);
            let label = self.string()?;
            let place = if self.eat(&["BEFORE"]) {
                NewPlace::Before(self.string()?)
            } else if self.eat(&["AFTER"]) {
                NewPlace::After(self.string()?)
            } else {
                NewPlace::Last
            };

            TypeEdit::AddValue {
                label,
                place,
                if_not_exists,
            }
        } else if self.eat(&["RENAME", "VALUE"]) {
            let from = self.string()?;

            self.expect(&["TO"])?;

            TypeEdit::RenameValue {
                from,
                to: self.string()?,
            }
        } else if self.eat(&["RENAME", "ATTRIBUTE"]) {
            let from = self.ident()?;

            self.expect(&["TO"])?;

            let to = self.ident()?;

            self.cascade();

            TypeEdit::RenameField { from, to }
        } else {
            let mut edits = self
                .items()?
                .into_iter()
                .map(Self::field_edit)
                .collect::<Read<Vec<_>>>()?;

            edits.sort_by_key(FieldEdit::pass);

            self.at = self.end;

            TypeEdit::Fields(edits)
        };

        self.finish()?;

        Ok(Change::AlterType { name, change })
    }

    /// One change of the fields of a composite type, up to the end.
    fn field_edit(mut self) -> Read<FieldEdit> {
        let edit = if self.eat(&["ADD", "ATTRIBUTE"]) {
            FieldEdit::Add(self.field()?)
        } else if self.eat(&["DROP", "ATTRIBUTE"]) {
            let if_exists = self.eat(&["IF", "EXISTS"]);

            FieldEdit::Drop {
                name: self.ident()?,
                if_exists,
            }
        } else {
            self.expect(&["ALTER", "ATTRIBUTE"])?;

            let name = self.ident()?;

            self.eat(&["SET", "DATA"]);
            self.expect(&["TYPE"])?;

            let ty = self.data_type()?;

            self.collation()?;

            FieldEdit::Type(NewColumn::new(name, ty))
        };

        self.cascade();
        self.finish()?;

        Ok(edit)
    }

    /// What follows `ALTER DOMAIN`.
    pub(super) fn alter_domain(mut self) -> Read<Change> {
        let (name, rename) = self.renamed_type()?;

        if let Some(change) = rename {
            return Ok(Change::AlterType { name, change });
        }

        if self.is(&["OWNER", "TO"]) || self.is(&["VALIDATE"]) {
            return Ok(Change::Nothing);
        }

        let change = if self.eat(&["RENAME", "CONSTRAINT"]) {
            let from = self.ident()?;

            self.expect(&["TO"])?;

            let to = self.ident()?;

            TypeEdit::DomainConstraint(DomainConstraint::Rename { from, to })
        } else if self.eat(&["DROP", "CONSTRAINT"]) {
            self.eat(&["IF", "EXISTS"]);

            let name = self.ident()?;

            self.cascade();

            TypeEdit::DomainConstraint(DomainConstraint::Drop(name))
        } else if !self.is(&["ADD", "GENERATED"]) && self.eat(&["ADD"]) {
            let constraint = if self.eat(&["CONSTRAINT"]) {
                Some(self.ident()?)
            } else {
                None
            };

            if self.is(&["CHECK"]) {
                return Ok(Change::Nothing);
            }

            self.expect(&["NOT", "NULL"])?;

            TypeEdit::DomainConstraint(DomainConstraint::NotNull(constraint))
        } else if let Some(edit) = self.column_edit()? {
            TypeEdit::Domain(edit)
        } else {
            return Ok(Change::Nothing);
        };

        self.finish()?;

        Ok(Change::AlterType { name, change })
    }
}
