//! `ALTER TABLE`.

use sqlparser::tokenizer::Token;

use crate::Supplied;
use crate::fold::parts::Value;
use crate::fold::sql::change::{AlterTable, Change, ColumnEdit, NewKey, NewName, Rule, TableEdit};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// How the clauses start that change nothing the schema so far holds.
const SKIPPED: [&[&str]; 20] = [
    &["VALIDATE", "CONSTRAINT"],
    &["ALTER", "CONSTRAINT"],
    &["ENABLE"],
    &["DISABLE"],
    &["FORCE", "ROW"],
    &["NO", "FORCE", "ROW"],
    &["CLUSTER", "ON"],
    &["SET", "WITHOUT"],
    &["SET", "WITH"],
    &["SET", "ACCESS", "METHOD"],
    &["SET", "TABLESPACE"],
    &["SET", "LOGGED"],
    &["SET", "UNLOGGED"],
    &["RESET"],
    &["OWNER", "TO"],
    &["REPLICA", "IDENTITY"],
    &["DEPENDS", "ON"],
    &["NO", "DEPENDS"],
    &["NOT", "OF"],
    &["DETACH", "PARTITION"],
];

/// How the clauses of a column start that change nothing of it here.
const SKIPPED_OF_COLUMN: [&[&str]; 5] = [
    &["SET", "STATISTICS"],
    &["SET", "STORAGE"],
    &["SET", "COMPRESSION"],
    &["RESET"],
    &["RESTART"],
];

/// The options of an identity that `SET` changes.
const SEQUENCE_OPTIONS: [&str; 7] = [
    "INCREMENT",
    "MINVALUE",
    "MAXVALUE",
    "START",
    "CACHE",
    "CYCLE",
    "NO",
];

impl Cursor<'_> {
    /// What follows `ALTER TABLE`.
    pub(super) fn alter_table(mut self) -> Read<Change> {
        let if_exists = self.eat(&["IF", "EXISTS"]);

        self.eat(&["ONLY"]);

        let name = self.name()?;

        self.eat_token(&Token::Mul);

        let above = self.statement.above(0);
        let edits = match self.rename_clause()? {
            Some(edit) => vec![edit],
            None => {
                let items = self.items()?;
                let alone = items.len() == 1;
                let mut edits = Vec::with_capacity(items.len());

                for item in items {
                    item.table_edit(&mut edits)?;
                }

                if let [TableEdit::AddColumn { column, .. }, ..] = edits.as_mut_slice()
                    && alone
                    && self.statement.above(self.at).is_none()
                    && let Some(above) = above
                {
                    column.docs = Some(match column.docs.take() {
                        Some(beside) => format!("{above}\n{beside}"),
                        None => above,
                    });
                }

                edits.sort_by_key(TableEdit::pass);

                edits
            }
        };

        Ok(Change::AlterTable(AlterTable {
            name,
            if_exists,
            edits,
        }))
    }

    /// A clause that stands alone: a new name or schema, or the new name of a
    /// column or constraint.
    fn rename_clause(&mut self) -> Read<Option<TableEdit>> {
        if let Some(name) = self.new_name()? {
            return Ok(Some(TableEdit::Rename(name)));
        }

        if !self.eat(&["RENAME"]) {
            return Ok(None);
        }

        let constraint = self.eat(&["CONSTRAINT"]);

        if !constraint
            && !matches!(self.word_ahead(1), Some(word) if word.eq_ignore_ascii_case("to"))
        {
            self.eat(&["COLUMN"]);
        }

        let from = self.ident()?;

        self.expect(&["TO"])?;

        let to = self.ident()?;

        self.finish()?;

        Ok(Some(if constraint {
            TableEdit::RenameConstraint { from, to }
        } else {
            TableEdit::RenameColumn { from, to }
        }))
    }

    /// One of the clauses between commas.
    fn table_edit(mut self, edits: &mut Vec<TableEdit>) -> Read<()> {
        if SKIPPED.iter().any(|start| self.is(start)) || self.is_storage() {
            return Ok(());
        }

        if self.eat(&["ADD"]) {
            if self.is_table_key() {
                edits.push(TableEdit::AddKeys(vec![self.added_key()?]));

                return Ok(());
            }

            return self.add_column(edits);
        }

        if self.eat(&["DROP"]) {
            let constraint = self.eat(&["CONSTRAINT"]);

            if !constraint {
                self.eat(&["COLUMN"]);
            }

            let if_exists = self.eat(&["IF", "EXISTS"]);
            let name = self.ident()?;
            let drops = self.cascade();

            self.finish()?;
            edits.push(if constraint {
                TableEdit::DropConstraint {
                    name,
                    if_exists,
                    drops,
                }
            } else {
                TableEdit::DropColumn {
                    name,
                    if_exists,
                    drops,
                }
            });

            return Ok(());
        }

        self.expect(&["ALTER"])?;
        self.eat(&["COLUMN"]);

        let name = self.ident()?;

        if let Some(edit) = self.column_edit()? {
            edits.push(TableEdit::AlterColumn { name, edit });
        }

        Ok(())
    }

    /// Whether `SET (..)` comes next, which sets storage parameters.
    fn is_storage(&self) -> bool {
        self.is(&["SET"]) && self.ahead(1) == Some(&Token::LParen)
    }

    /// A constraint of the table. PostgreSQL doesn't report a `NOT NULL` it
    /// hasn't checked, so one can't be told from a column without.
    fn added_key(self) -> Read<NewKey> {
        let unchecked = self
            .rest()
            .to_ascii_uppercase()
            .trim_end()
            .ends_with("VALID");
        let key = self.table_key();

        match key {
            Ok(key) if key.rule == Rule::NotNull && unchecked => Err(Unread),
            key => key,
        }
    }

    /// What follows `ADD`: a column, whose keys are added after all columns.
    fn add_column(mut self, edits: &mut Vec<TableEdit>) -> Read<()> {
        self.eat(&["COLUMN"]);

        let if_not_exists = self.eat(&["IF", "NOT", "EXISTS"]);
        let mut keys = Vec::new();
        let mut column = self.column(&mut keys)?;
        let clause = self.statement.tokens[..self.at]
            .iter()
            .rposition(|lexeme| is_add(&lexeme.token));

        if let Some(clause) = clause {
            column.docs = self.statement.around(clause, self.end);
        }

        let own = if if_not_exists {
            std::mem::take(&mut keys)
        } else {
            Vec::new()
        };

        edits.push(TableEdit::AddColumn {
            column,
            keys: own,
            if_not_exists,
        });

        let (indexed, others): (Vec<_>, Vec<_>) =
            keys.into_iter().partition(|key| key.rule.has_index());

        edits.extend((!indexed.is_empty()).then_some(TableEdit::AddKeys(indexed)));
        edits.extend(others.into_iter().map(|key| TableEdit::AddKeys(vec![key])));

        Ok(())
    }

    /// What follows the name in `ALTER COLUMN` or `ALTER DOMAIN`; `None` if
    /// it changes nothing here.
    pub(super) fn column_edit(&mut self) -> Read<Option<ColumnEdit>> {
        if SKIPPED_OF_COLUMN.iter().any(|start| self.is(start)) || self.is_storage() {
            return Ok(None);
        }

        let edit = if self.eat(&["TYPE"]) || self.eat(&["SET", "DATA", "TYPE"]) {
            let ty = self.data_type()?;

            self.collation()?;

            if self.eat(&["USING"]) {
                self.at = self.end;
            }

            ColumnEdit::Type(ty)
        } else if self.eat(&["SET", "NOT", "NULL"]) {
            ColumnEdit::Nullable(false)
        } else if self.eat(&["DROP", "NOT", "NULL"]) {
            ColumnEdit::Nullable(true)
        } else if self.eat(&["SET", "DEFAULT"]) {
            let (supplied, value) = self.default_value()?;

            self.at = self.end;

            ColumnEdit::Supplied(supplied, value)
        } else if self.eat(&["DROP", "DEFAULT"]) {
            ColumnEdit::Unsupplied(Supplied::Default)
        } else if self.eat(&["ADD", "GENERATED"]) {
            let (supplied, value) = self.generated()?;

            ColumnEdit::Supplied(supplied, value)
        } else if self.eat(&["DROP", "IDENTITY"]) {
            self.eat(&["IF", "EXISTS"]);

            ColumnEdit::Unsupplied(Supplied::Identity)
        } else if self.eat(&["DROP", "EXPRESSION"]) {
            self.eat(&["IF", "EXISTS"]);

            ColumnEdit::Unsupplied(Supplied::Computed)
        } else if self.eat(&["SET", "EXPRESSION"]) {
            self.expect(&["AS"])?;

            let text = self.parens()?.rest().to_owned();

            ColumnEdit::Supplied(Some(Supplied::Computed), Value::Expression(text))
        } else if self.is(&["SET", "GENERATED"]) || self.sets_sequence() {
            return Ok(None);
        } else {
            return Err(Unread);
        };

        self.finish()?;

        Ok(Some(edit))
    }

    /// Whether `SET` and an option of the sequence of an identity come next.
    fn sets_sequence(&self) -> bool {
        self.is(&["SET"])
            && self.word_ahead(1).is_some_and(|word| {
                SEQUENCE_OPTIONS
                    .iter()
                    .any(|option| word.eq_ignore_ascii_case(option))
            })
    }
}

fn is_add(token: &Token) -> bool {
    matches!(token, Token::Word(word)
        if word.quote_style.is_none() && word.value.eq_ignore_ascii_case("add"))
}

/// The passes of PostgreSQL's `ALTER TABLE`, in the order it runs them.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) enum Pass {
    Drop,
    Type,
    AddColumn,
    NotNull,
    IndexKey,
    OtherKey,
    Value,
    Rename,
}

impl TableEdit {
    /// When PostgreSQL makes the change, whatever the order written: what
    /// goes, new types, new columns, then what is added to them.
    fn pass(&self) -> Pass {
        match self {
            Self::DropColumn { .. }
            | Self::DropConstraint { .. }
            | Self::AlterColumn {
                edit: ColumnEdit::Nullable(true) | ColumnEdit::Unsupplied(_),
                ..
            } => Pass::Drop,
            Self::AlterColumn {
                edit: ColumnEdit::Type(_),
                ..
            } => Pass::Type,
            Self::AddColumn { .. } => Pass::AddColumn,
            Self::AlterColumn {
                edit: ColumnEdit::Nullable(false),
                ..
            } => Pass::NotNull,
            Self::AddKeys(keys) if keys.iter().any(|key| key.rule.has_index()) => Pass::IndexKey,
            Self::AddKeys(_) => Pass::OtherKey,
            Self::AlterColumn { .. } => Pass::Value,
            Self::RenameColumn { .. }
            | Self::RenameConstraint { .. }
            | Self::Rename(NewName::Name(_) | NewName::Schema(_)) => Pass::Rename,
        }
    }
}
