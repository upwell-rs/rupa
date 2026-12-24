//! [`StatementInfo`]: what is reported about a statement.

use crate::dialect::DialectId;
use crate::ir::Statement;

/// What is reported about a statement.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub struct StatementInfo<'a> {
    /// The database's dialect.
    pub dialect: DialectId,
    /// What the statement does.
    pub operation: Operation,
    /// The statement's text, if it may be reported.
    pub sql: SqlText<'a>,
}

impl<'a> StatementInfo<'a> {
    /// Describes `statement`, sent as `sql`.
    pub fn new(dialect: DialectId, statement: &Statement, sql: SqlText<'a>) -> Self {
        Self {
            dialect,
            operation: Operation::of(statement),
            sql,
        }
    }
}

/// What a statement does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Operation {
    /// `SELECT`, which includes counting, `EXISTS` and applying a security
    /// context.
    Select,
    /// `INSERT`.
    Insert,
    /// `UPDATE`.
    Update,
    /// `DELETE`.
    Delete,
    /// Raw SQL, which rupa does not parse.
    Raw,
    /// Taking or releasing an advisory lock.
    Lock,
}

impl Operation {
    /// What `statement` does.
    pub const fn of(statement: &Statement) -> Self {
        match statement {
            Statement::Select(_)
            | Statement::Exists(_)
            | Statement::Count(_)
            | Statement::ApplySecurity(_) => Self::Select,
            Statement::Insert(_) => Self::Insert,
            Statement::Update(_) => Self::Update,
            Statement::Delete(_) => Self::Delete,
            Statement::Raw(_) => Self::Raw,
            Statement::Lock(_) => Self::Lock,
        }
    }

    /// The operation as events spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Insert => "insert",
            Self::Update => "update",
            Self::Delete => "delete",
            Self::Raw => "raw",
            Self::Lock => "lock",
        }
    }
}

/// A statement's text, as far as it may be reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum SqlText<'a> {
    /// Text fixed at compile time but for its placeholders.
    Fixed(&'a str),
    /// The text holds SQL or names made at run time, which may contain data,
    /// so it is never reported. A driver uses this for every statement its
    /// cache does not keep.
    Runtime,
}

/// `None` stands for text that may not be reported.
impl<'a> From<Option<&'a str>> for SqlText<'a> {
    fn from(sql: Option<&'a str>) -> Self {
        sql.map_or(Self::Runtime, Self::Fixed)
    }
}
