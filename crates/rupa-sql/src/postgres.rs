use std::fmt::Write as _;

use rupa_core::ir::PathSeg;
use rupa_core::{DialectId, SqlType};

use crate::RenderError;
use crate::writer::{Syntax, UpsertSyntax, common_tx, isolation_sql, unnamed};
use rupa_core::ir::{IsolationLevel, TxAccess, TxStatement};

pub(crate) struct Postgres;

/// Writes the type `ty` is cast to: `elem[]` for an array of `elem`.
fn cast_type(ty: SqlType, out: &mut String) -> Result<(), RenderError> {
    if let SqlType::Custom(custom) = ty
        && let Some(element) = custom.element()
    {
        cast_type(element, out)?;
        out.push_str("[]");

        return Ok(());
    }

    out.push_str(scalar_cast_type(ty)?);

    Ok(())
}

/// The type `ty` is cast to, when it is no array.
fn scalar_cast_type(ty: SqlType) -> Result<&'static str, RenderError> {
    Ok(match ty {
        SqlType::Bool => "boolean",
        SqlType::I16 => "smallint",
        SqlType::I32 => "integer",
        SqlType::I64 => "bigint",
        SqlType::F32 => "real",
        SqlType::F64 => "double precision",
        SqlType::Text => "text",
        SqlType::Bytes => "bytea",
        SqlType::Uuid => "uuid",
        SqlType::Date => "date",
        SqlType::Time => "time",
        SqlType::Timestamp => "timestamp",
        SqlType::TimestampTz => "timestamptz",
        SqlType::Json => "jsonb",
        SqlType::Decimal => "numeric",
        SqlType::Custom(custom) => match custom.name {
            Some(name) => name.quoted(),
            None => unnamed(custom, DialectId::Postgres, "text")?,
        },
    })
}

impl Syntax for Postgres {
    /// A row inserted by this statement has no deleting transaction yet
    /// (`xmax = 0`); one updated by `DO UPDATE` carries this transaction's id.
    fn upsert(&self) -> UpsertSyntax {
        UpsertSyntax::OnConflict {
            existing: "rupa_existing",
            constraint_target: true,
            inserted: Some("(xmax = 0)"),
        }
    }

    fn placeholder(&self, n: usize, out: &mut String) {
        let _ = write!(out, "${n}");
    }

    fn cast(&self, inner: &str, ty: SqlType) -> Result<String, RenderError> {
        let mut out = format!("CAST({inner} AS ");

        cast_type(ty, &mut out)?;
        out.push(')');

        Ok(out)
    }

    /// `CAST(x AS varchar(N))`: an explicit cast cuts longer text silently.
    fn varchar_cast_open(&self, out: &mut String) {
        out.push_str("CAST(");
    }

    fn varchar_cast_close(&self, len: u32, out: &mut String) {
        let _ = write!(out, " AS varchar({len}))");
    }

    fn tx(&self, statement: &TxStatement) -> Result<String, RenderError> {
        if let Some(sql) = common_tx(statement) {
            return Ok(sql);
        }

        let TxStatement::Begin(options) = statement else {
            unreachable!()
        };
        let mut sql = String::from("BEGIN");
        let isolation = match options.access {
            TxAccess::Snapshot => Some(options.isolation.unwrap_or(IsolationLevel::RepeatableRead)),
            _ => options.isolation,
        };

        if let Some(level) = isolation {
            sql.push_str(" ISOLATION LEVEL ");
            sql.push_str(isolation_sql(level));
        }

        match options.access {
            TxAccess::ReadWrite | TxAccess::Write => {}
            TxAccess::ReadOnly | TxAccess::Snapshot => sql.push_str(" READ ONLY"),
            access => return Err(RenderError::UnsupportedTxAccess(access)),
        }

        Ok(sql)
    }

    /// `"col" -> 'a' -> 0 ->> 'b'`. Keys are author-written static text,
    /// rendered as string literals rather than bound, so that expression
    /// indexes on `col ->> 'key'` still match.
    fn json_path(
        &self,
        column: &str,
        path: &[PathSeg],
        as_text: bool,
        out: &mut String,
    ) -> Result<(), RenderError> {
        out.push_str(column);
        for (i, seg) in path.iter().enumerate() {
            let last = i + 1 == path.len();
            out.push_str(if last && as_text { " ->> " } else { " -> " });
            match seg {
                PathSeg::Key(k) => string_literal(k, out)?,
                PathSeg::Index(n) => {
                    let _ = write!(out, "{n}");
                }
            }
        }

        Ok(())
    }

    fn casts_integer_sum(&self) -> bool {
        true
    }

    fn qualifies_custom_operators(&self) -> bool {
        true
    }
}

/// A string literal that means the same regardless of
/// `standard_conforming_strings`: plain `'...'` when the text has no
/// backslash, otherwise an `E'...'` escape string.
fn string_literal(s: &'static str, out: &mut String) -> Result<(), RenderError> {
    if s.contains('\0') {
        return Err(RenderError::InvalidJsonKey(s));
    }

    let escape = s.contains('\\');
    if escape {
        out.push('E');
    }

    out.push('\'');
    for c in s.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str("\\\\"),
            c => out.push(c),
        }
    }

    out.push('\'');
    Ok(())
}
