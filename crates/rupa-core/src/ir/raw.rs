//! Raw SQL: its fragments, names and parameters, in order.

use std::borrow::Cow;

use super::Slot;
use crate::value::Value;

/// Raw SQL escape hatch. Fragments are static text, unless added as
/// [`RawPart::Unchecked`]; parameters are bound and rendered with the target
/// dialect's placeholder syntax. Not portable across dialects: the SQL text
/// itself is the author's responsibility.
#[derive(Debug, Clone, PartialEq, Default)]
pub struct RawSql {
    /// The fragments, names and parameters, in order.
    pub parts: Vec<RawPart>,
}

#[derive(Debug, Clone, PartialEq)]
/// A piece of raw SQL. Deliberately exhaustive: a new part must break every
/// renderer's match.
pub enum RawPart {
    /// Static SQL text.
    Sql(&'static str),
    /// One name chosen at run time, unquoted: rendered as an identifier quoted
    /// for the dialect. An empty name, or one holding NUL, doesn't render.
    Ident(Cow<'static, str>),
    /// SQL text made at run time, rendered as it is. Never user input.
    Unchecked(Cow<'static, str>),
    /// A bound parameter: slot `n` of the values bound with the statement.
    Param(Slot),
    /// A bound parameter whose value the statement carries.
    Value(Value),
}
