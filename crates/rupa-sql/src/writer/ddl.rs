//! DDL mode: the writer rendering an expression for a schema object.
//!
//! Nothing is bound: values are written as checked literals, or refused. The
//! column set is the table's, so a column of another table is refused, and
//! calls DDL cannot hold (aggregates, window functions, well-known volatile
//! built-ins) are refused after DSL lowering, so a lowered call is checked
//! like a written one. The IR has no subquery node, so none can be written.

use std::cell::RefCell;

use rupa_core::column::ColumnMeta;
use rupa_core::ir::{AggregateFn, ColumnRef, ExprNode, TableRef};
use rupa_core::schema::ColumnDef;
use rupa_core::{Dialect, Value};

use super::builtins::{self, Builtin};
use super::{Syntax, Writer, prec};
use crate::RenderError;
use crate::ddl::{ExprRefusal, SchemaError, literal};

/// What the writer knows about the schema object it renders for.
pub(crate) struct Mode<'a> {
    /// The object holding the expression, named in refusals.
    pub(crate) object: &'static str,
    /// The table the object belongs to: a column of a typed handle must be
    /// one of its.
    pub(crate) table: TableRef,
    /// The columns the expression may name, if known.
    pub(crate) scope: Option<&'a [ColumnMeta]>,
    /// The columns the table is created with, inside `CREATE TABLE`: a
    /// column it lacks is refused even when the scope names it.
    pub(crate) defined: Option<&'a [ColumnDef]>,
    /// Refusals for columns the dialect cannot use here, each naming its
    /// column.
    pub(crate) restricted: &'a [ExprRefusal],
    /// How to write the columns, when the expression is folded into a schema.
    pub(crate) names: Option<&'a ColumnNames<'a>>,
}

/// The columns an expression names: those renamed since it was written, and
/// which ones the writer has met.
#[derive(Debug, Default)]
pub(crate) struct ColumnNames<'a> {
    /// Each renamed column, with its name now.
    pub(crate) renamed: &'a [(&'static str, &'static str)],
    /// Every column written, under the name the expression has for it.
    pub(crate) written: RefCell<Vec<&'static str>>,
}

impl ColumnNames<'_> {
    /// The name `column` has now.
    pub(crate) fn current(&self, column: &'static str) -> &'static str {
        self.renamed
            .iter()
            .find(|(written, _)| *written == column)
            .map_or(column, |(_, now)| now)
    }
}

impl<'a> Writer<'a> {
    /// A writer for one expression of a schema object.
    pub(crate) fn for_ddl(
        dialect: &'a dyn Dialect,
        syntax: &'a dyn Syntax,
        mode: Mode<'a>,
    ) -> Self {
        Self {
            ddl: Some(mode),
            ..Self::new(dialect, syntax)
        }
    }

    /// The SQL of `node`, with every value inline.
    pub(crate) fn ddl_expr(mut self, node: &ExprNode) -> Result<String, RenderError> {
        self.expr(node, prec::ANY)?;

        Ok(self.sql)
    }

    /// A value of the expression: a bound parameter, or in DDL mode a
    /// checked literal.
    pub(super) fn value(&mut self, value: &Value) -> Result<(), RenderError> {
        if self.ddl.is_none() {
            self.param(value);

            return Ok(());
        }

        if value.is_null() {
            self.sql.push_str("NULL");

            return Ok(());
        }

        let dialect = self.dialect.id();
        let cast = literal::bound_type(value, dialect);
        let mut literal = String::new();

        if literal::write(value, dialect, &mut literal).is_none() {
            return Err(self.refuse(ExprRefusal::Literal {
                ty: value.sql_type(),
            }));
        }

        if let Some(ty) = cast {
            self.sql.push_str("CAST(");
            self.sql.push_str(&literal);
            self.sql.push_str(" AS ");
            self.sql.push_str(ty);
            self.sql.push(')');
        } else {
            self.sql.push_str(&literal);
        }

        Ok(())
    }

    /// Refuses calls of the target dialect's built-ins that DDL cannot hold
    /// (see [`builtins::classify`]).
    pub(super) fn check_function(
        &self,
        name: &'static str,
        arguments: usize,
    ) -> Result<(), RenderError> {
        if self.ddl.is_none() {
            return Ok(());
        }

        let dialect = self.dialect.id();

        match builtins::classify(name, arguments, dialect) {
            Some(Builtin::Aggregate) => Err(self.refuse(ExprRefusal::Aggregate { function: name })),
            Some(Builtin::Window) => Err(self.refuse(ExprRefusal::Window { function: name })),
            Some(Builtin::Volatile) => Err(self.refuse(ExprRefusal::Volatile { function: name })),
            None => Ok(()),
        }
    }

    /// Refuses an aggregate in DDL.
    pub(super) fn check_aggregate(&self, function: AggregateFn) -> Result<(), RenderError> {
        match self.ddl {
            Some(_) => Err(self.refuse(ExprRefusal::Aggregate {
                function: function.name(),
            })),
            None => Ok(()),
        }
    }

    pub(super) fn check_subquery(&self) -> Result<(), RenderError> {
        match self.ddl {
            Some(_) => Err(self.refuse(ExprRefusal::Subquery)),
            None => Ok(()),
        }
    }

    pub(super) fn check_column(&self, column: ColumnRef) -> Result<(), RenderError> {
        let Some(mode) = &self.ddl else {
            return Ok(());
        };

        let known = mode
            .scope
            .is_none_or(|columns| columns.iter().any(|c| c.name == column.name))
            && mode
                .defined
                .is_none_or(|columns| columns.iter().any(|c| c.name == column.name));
        let owned = column.table.is_none_or(|table| table == mode.table);

        if column.source.0 != 0 || column.depth != 0 || !known || !owned {
            return Err(self.refuse(ExprRefusal::Column {
                column: column.name,
                table: column.table,
                expected: mode.table,
            }));
        }

        if let Some(reason) = mode
            .restricted
            .iter()
            .find(|reason| restricted_column(reason) == Some(column.name))
        {
            return Err(self.refuse(*reason));
        }

        Ok(())
    }

    /// The name to write for column `name`: its own, or in a schema object
    /// folded past a rename, the one it has now.
    pub(super) fn current_name(&self, name: &'static str) -> &'static str {
        let Some(names) = self.ddl.as_ref().and_then(|mode| mode.names) else {
            return name;
        };

        names.written.borrow_mut().push(name);

        names.current(name)
    }

    fn refuse(&self, reason: ExprRefusal) -> RenderError {
        SchemaError::Expression {
            object: self.ddl.as_ref().map_or("", |mode| mode.object),
            dialect: self.dialect.id(),
            reason,
        }
        .into()
    }
}

fn restricted_column(reason: &ExprRefusal) -> Option<&'static str> {
    match reason {
        ExprRefusal::AutoIncrementColumn { column }
        | ExprRefusal::ReferentialActionColumn { column } => Some(column),
        _ => None,
    }
}
