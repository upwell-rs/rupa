//! A script as the changes of its statements, and the scripts read ahead.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use rupa_core::DialectId;
use sqlparser::dialect::{Dialect, PostgreSqlDialect};

use super::change::Change;
use super::postgres;
use super::statement::{Lines, Statement};
use crate::fold::SyntaxError;
use crate::script::split_script;
use crate::{Engine, ScriptError};

/// What an engine adds to the fold for its SQL to be read.
struct Reader {
    dialect: DialectId,
    tokens: &'static (dyn Dialect + Sync),
    read: fn(&Statement<'_>) -> Change,
}

/// The reader of `engine`; `None` if its SQL can't be read yet.
fn reader(engine: Engine) -> Option<Reader> {
    match engine {
        Engine::Postgres => Some(Reader {
            dialect: DialectId::Postgres,
            tokens: &PostgreSqlDialect {},
            read: postgres::read,
        }),
        Engine::MySql | Engine::Sqlite => None,
    }
}

/// The statements of a script.
#[derive(Debug)]
pub(in crate::fold) struct Script(pub(super) Vec<ReadStatement>);

/// What was read of one statement.
#[derive(Debug)]
pub(in crate::fold) struct ReadStatement {
    /// The line it starts on, from 0.
    pub(super) line: usize,
    /// Its bytes in the script.
    pub(super) range: Range<usize>,
    pub(super) change: Result<Change, SyntaxError>,
}

impl Script {
    /// The statements of `sql` on `engine`; `None` if its SQL can't be read.
    pub(super) fn read(engine: Engine, sql: &str) -> Option<Result<Self, ScriptError>> {
        let reader = reader(engine)?;

        Some(split_script(sql, reader.dialect).map(|ranges| {
            let lines = Lines::of(sql);

            Self(
                ranges
                    .into_iter()
                    .enumerate()
                    .map(|(position, range)| reader.statement(sql, &lines, range, position == 0))
                    .collect(),
            )
        }))
    }
}

impl Reader {
    fn statement(
        &self,
        sql: &str,
        lines: &Lines,
        range: Range<usize>,
        first: bool,
    ) -> ReadStatement {
        let start = range.start + sql[range.clone()].len() - sql[range.clone()].trim_start().len();
        let read = Statement::read(sql, lines, range.clone(), self.tokens);
        let begins = match &read {
            Ok(statement) => statement
                .tokens
                .first()
                .map_or(start, |token| token.range.start),
            Err(_) => start,
        };
        let change = read.map_err(SyntaxError::new).map(|mut statement| {
            if first {
                statement.drop_header();
            }

            (self.read)(&statement)
        });

        ReadStatement {
            line: lines.line(begins),
            range: begins..range.end,
            change,
        }
    }
}

/// Scripts read ahead by their text, for a catalog whose plans are folded
/// many times.
#[derive(Debug, Default)]
pub(crate) struct Scripts(HashMap<String, Option<Result<Script, ScriptError>>>);

impl Scripts {
    /// Reads each of `scripts` as `engine` would run it.
    pub(crate) fn read<'s>(
        engine: Engine,
        scripts: impl IntoIterator<Item = &'s str>,
    ) -> Arc<Self> {
        Arc::new(Self(
            scripts
                .into_iter()
                .map(|sql| (sql.to_owned(), Script::read(engine, sql)))
                .collect(),
        ))
    }

    pub(super) fn get(&self, sql: &str) -> Option<&Option<Result<Script, ScriptError>>> {
        self.0.get(sql)
    }
}
