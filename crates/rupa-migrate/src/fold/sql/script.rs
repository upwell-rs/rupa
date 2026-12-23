//! A script as the changes of its statements, and the scripts read ahead.

use std::collections::HashMap;
use std::ops::Range;
use std::sync::Arc;

use rupa_core::DialectId;
use rupa_sql::script::{Backslash, Grammar};
use sqlparser::dialect::{Dialect, PostgreSqlDialect, SQLiteDialect};

use super::change::Change;
use super::mysql;
use super::postgres;
use super::sqlite;
use super::statement::{Lines, Statement};
use crate::fold::SyntaxError;
use crate::script::split_script;
use crate::{Engine, ScriptError};

/// What the text of a script is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold) enum Extent {
    /// A file, whose first `--` lines are its header.
    File,
    /// What follows the header of a file, or a step of a plan.
    Part,
}

/// What an engine adds to the fold for its SQL to be read.
struct Reader {
    dialect: DialectId,
    grammar: Grammar,
    tokens: &'static (dyn Dialect + Sync),
    read: fn(&Statement<'_>) -> Change,
}

/// What the text of a script of `engine` is made of. A migration's session
/// takes a backslash as it is on MySQL.
pub(super) const fn grammar(engine: Engine) -> Grammar {
    match engine {
        Engine::Postgres => Grammar::Postgres,
        Engine::MySql => Grammar::MySql(Backslash::Literal),
        Engine::Sqlite => Grammar::Sqlite,
    }
}

/// The reader of `engine`.
fn reader(engine: Engine) -> Reader {
    let grammar = grammar(engine);

    match engine {
        Engine::Postgres => Reader {
            dialect: DialectId::Postgres,
            grammar,
            tokens: &PostgreSqlDialect {},
            read: postgres::read,
        },
        Engine::MySql => Reader {
            dialect: DialectId::MySql,
            grammar,
            tokens: &mysql::Tokens,
            read: mysql::read,
        },
        Engine::Sqlite => Reader {
            dialect: DialectId::Sqlite,
            grammar,
            tokens: &SQLiteDialect {},
            read: sqlite::read,
        },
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
    /// The statements of `sql` on `engine`.
    pub(super) fn read(engine: Engine, sql: &str, extent: Extent) -> Result<Self, ScriptError> {
        let reader = reader(engine);

        split_script(sql, reader.dialect).map(|ranges| {
            let lines = Lines::of(sql);

            Self(
                ranges
                    .into_iter()
                    .enumerate()
                    .map(|(position, range)| {
                        let headed = position == 0 && extent == Extent::File;

                        reader.statement(sql, &lines, range, headed)
                    })
                    .collect(),
            )
        })
    }
}

impl Reader {
    fn statement(
        &self,
        sql: &str,
        lines: &Lines,
        range: Range<usize>,
        headed: bool,
    ) -> ReadStatement {
        let start = range.start + sql[range.clone()].len() - sql[range.clone()].trim_start().len();
        let read = Statement::read(sql, lines, range.clone(), self.tokens, self.grammar);
        let begins = match &read {
            Ok(statement) => statement
                .tokens
                .first()
                .map_or(start, |token| token.range.start),
            Err(_) => start,
        };
        let change = read.map_err(SyntaxError::new).map(|mut statement| {
            if headed {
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

/// The scripts of plan steps, read ahead by their text, for a catalog whose plans are folded
/// many times.
#[derive(Debug, Default)]
pub(crate) struct Scripts(HashMap<String, Result<Script, ScriptError>>);

impl Scripts {
    /// Reads each of `scripts` as `engine` would run it.
    pub(crate) fn read<'s>(
        engine: Engine,
        scripts: impl IntoIterator<Item = &'s str>,
    ) -> Arc<Self> {
        Arc::new(Self(
            scripts
                .into_iter()
                .map(|sql| (sql.to_owned(), Script::read(engine, sql, Extent::Part)))
                .collect(),
        ))
    }

    pub(super) fn get(&self, sql: &str) -> Option<&Result<Script, ScriptError>> {
        self.0.get(sql)
    }
}
