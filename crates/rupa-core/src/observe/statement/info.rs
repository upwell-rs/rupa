//! [`StatementInfo`]: what is reported about a statement.

use crate::dialect::DialectId;
use crate::ir::{AggregateArg, AggregateFn, ExprNode, Select, Statement};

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
    #[inline]
    pub fn new(dialect: DialectId, statement: &Statement, sql: SqlText<'a>) -> Self {
        Self {
            dialect,
            operation: Operation::of(statement),
            sql,
        }
    }

    /// Describes a script of hand-written SQL, whose text is not reported.
    pub const fn script(dialect: DialectId) -> StatementInfo<'static> {
        StatementInfo {
            dialect,
            operation: Operation::Raw,
            sql: SqlText::Runtime,
        }
    }
}

/// What a statement does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Operation {
    /// `SELECT` of rows.
    Select,
    /// `SELECT EXISTS`.
    Exists,
    /// `SELECT COUNT`.
    Count,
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
    /// Applying a security context to a transaction.
    Security,
}

impl Operation {
    /// What `statement` does.
    #[inline]
    pub fn of(statement: &Statement) -> Self {
        match statement {
            Statement::Select(select) if counts_rows(select) => Self::Count,
            Statement::Select(_) => Self::Select,
            Statement::Exists(_) => Self::Exists,
            Statement::Count(_) => Self::Count,
            Statement::Insert(_) => Self::Insert,
            Statement::Update(_) => Self::Update,
            Statement::Delete(_) => Self::Delete,
            Statement::Raw(_) => Self::Raw,
            Statement::Lock(_) => Self::Lock,
            Statement::ApplySecurity(_) => Self::Security,
        }
    }

    /// The operation as events spell it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Select => "select",
            Self::Exists => "exists",
            Self::Count => "count",
            Self::Insert => "insert",
            Self::Update => "update",
            Self::Delete => "delete",
            Self::Raw => "raw",
            Self::Lock => "lock",
            Self::Security => "security",
        }
    }
}

/// Whether `select` yields the number of its rows and nothing else, as
/// `count()` builds it: only a grouped one is a [`Statement::Count`].
#[inline]
fn counts_rows(select: &Select) -> bool {
    match &select.projection[..] {
        [ExprNode::Aggregate(aggregate)] => {
            aggregate.function == AggregateFn::Count
                && matches!(aggregate.arg, AggregateArg::Rows)
                && aggregate.window.is_none()
                && select.group_by.is_empty()
        }
        _ => false,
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

impl<'a> SqlText<'a> {
    /// The text, if it may be reported.
    pub(in crate::observe) const fn fixed(self) -> Option<&'a str> {
        match self {
            Self::Fixed(sql) => Some(sql),
            Self::Runtime => None,
        }
    }
}

/// `None` stands for text that may not be reported.
impl<'a> From<Option<&'a str>> for SqlText<'a> {
    #[cfg_attr(
        not(any(feature = "tracing", feature = "log", feature = "metrics")),
        inline
    )]
    fn from(sql: Option<&'a str>) -> Self {
        sql.map_or(Self::Runtime, Self::Fixed)
    }
}
