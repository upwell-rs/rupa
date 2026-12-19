//! Table and column comments, written as checked literals.
//!
//! PostgreSQL sets every comment with `COMMENT ON`. MySQL writes a column's
//! comment inside its definition and a table's as a table option. SQLite
//! stores none: the text is still checked, so a plan it accepts is not
//! refused elsewhere for a NUL.

use rupa_core::DialectId;
use rupa_core::ir::TableRef;
use rupa_core::schema::ColumnDef;

use super::column::KeyForm;
use super::render::Ddl;
use super::{SchemaError, literal};

/// The longest table comment MySQL keeps, in characters.
const MYSQL_TABLE_COMMENT: usize = 2048;

/// The longest column comment MySQL keeps, in characters.
const MYSQL_COLUMN_COMMENT: usize = 1024;

/// What a comment-only operation renders as on a dialect without comments.
const NOTHING: &str = "/* this dialect stores no comments */";

impl Ddl<'_> {
    /// The comments of a table or column just created, after its statement:
    /// `; COMMENT ON ..` for each on PostgreSQL, and the table's own option
    /// on MySQL, whose columns carry theirs already.
    pub(super) fn comments(
        &mut self,
        table: TableRef,
        comment: Option<&'static str>,
        columns: &[ColumnDef],
    ) -> Result<(), SchemaError> {
        let of_table = comment.map(|text| (None, text));
        let of_columns = columns
            .iter()
            .filter_map(|column| column.comment.map(|text| (Some(column.name), text)));

        for (column, text) in of_table.into_iter().chain(of_columns) {
            let literal = self.comment_literal(table, column, text)?;

            match (self.dialect, column) {
                (DialectId::Postgres, _) => {
                    self.sql.push_str("; ");
                    self.comment_on(table, column, &literal);
                }
                (DialectId::MySql, None) => self.table_option(&literal),
                _ => {}
            }
        }

        Ok(())
    }

    /// Sets a table's comment, or removes it with `None`.
    pub(super) fn comment_table(
        &mut self,
        table: TableRef,
        comment: Option<&'static str>,
    ) -> Result<(), SchemaError> {
        let literal = self.changed_literal(table, None, comment)?;

        match self.dialect {
            DialectId::Postgres => self.comment_on(table, None, &literal),
            DialectId::MySql => {
                self.alter(table);
                self.table_option(&literal);
            }
            _ => self.sql.push_str(NOTHING),
        }

        Ok(())
    }

    /// Sets a column's comment to the one it carries, or removes it. MySQL
    /// restates the column, without the constraints it would add again.
    pub(super) fn comment_column(
        &mut self,
        table: TableRef,
        column: &ColumnDef,
    ) -> Result<(), SchemaError> {
        let literal = self.changed_literal(table, Some(column.name), column.comment)?;

        match self.dialect {
            DialectId::Postgres => self.comment_on(table, Some(column.name), &literal),
            DialectId::MySql => {
                self.alter(table);
                self.sql.push_str(" MODIFY COLUMN ");
                self.definition(column, KeyForm::Plain)?;
                self.column_attribute(&literal);
            }
            _ => self.sql.push_str(NOTHING),
        }

        Ok(())
    }

    /// The comment inside a MySQL column definition.
    pub(super) fn inline_comment(
        &mut self,
        table: TableRef,
        column: &'static str,
        text: &'static str,
    ) -> Result<(), SchemaError> {
        let literal = self.comment_literal(table, Some(column), text)?;

        self.column_attribute(&literal);

        Ok(())
    }

    fn comment_on(&mut self, table: TableRef, column: Option<&'static str>, literal: &str) {
        self.sql.push_str(match column {
            Some(_) => "COMMENT ON COLUMN ",
            None => "COMMENT ON TABLE ",
        });
        self.table(table);

        if let Some(column) = column {
            self.sql.push('.');
            self.ident(column);
        }

        self.sql.push_str(" IS ");
        self.sql.push_str(literal);
    }

    fn table_option(&mut self, literal: &str) {
        self.sql.push_str(" COMMENT = ");
        self.sql.push_str(literal);
    }

    fn column_attribute(&mut self, literal: &str) {
        self.sql.push_str(" COMMENT ");
        self.sql.push_str(literal);
    }

    /// What a comment is changed to. MySQL has no `NULL` comment: an empty
    /// one is none.
    fn changed_literal(
        &self,
        table: TableRef,
        column: Option<&'static str>,
        comment: Option<&'static str>,
    ) -> Result<String, SchemaError> {
        match comment {
            Some(text) => self.comment_literal(table, column, text),
            None if self.dialect == DialectId::MySql => Ok("''".to_owned()),
            None => Ok("NULL".to_owned()),
        }
    }

    fn comment_literal(
        &self,
        table: TableRef,
        column: Option<&'static str>,
        text: &'static str,
    ) -> Result<String, SchemaError> {
        let limit = match column {
            Some(_) => MYSQL_COLUMN_COMMENT,
            None => MYSQL_TABLE_COMMENT,
        };

        if self.dialect == DialectId::MySql && text.chars().count() > limit {
            return Err(SchemaError::CommentLength {
                table,
                column,
                limit,
            });
        }

        if self.dialect == DialectId::MySql
            && let Some(character) = text.chars().find(|character| *character > '\u{FFFF}')
        {
            return Err(SchemaError::CommentCharacter {
                table,
                column,
                character,
            });
        }

        let mut literal = String::new();

        literal::quoted(text, self.dialect, &mut literal).ok_or(SchemaError::Comment {
            table,
            column,
            dialect: self.dialect,
        })?;

        Ok(literal)
    }
}
