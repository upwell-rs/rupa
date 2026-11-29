use rupa::drivers::sqlite::SqlitePool;
use rupa::sql::script::{Grammar, TokenKind, Tokens};
use rupa::{DbConfig, raw};

/// An in-memory SQLite pool with `schema`, `;`-separated statements without
/// triggers, applied.
pub fn open(schema: &'static str) -> Result<SqlitePool, Box<dyn std::error::Error>> {
    let pool = SqlitePool::connect(&DbConfig::new("sqlite::memory:"))?;

    for statement in statements(schema)? {
        raw().sql(statement).execute::<u64>().execute(&pool)?;
    }

    Ok(pool)
}

/// Cuts `schema` at the shared lexer's terminators, so `;` inside quotes and
/// comments stays in its statement. `Script` never splits SQLite, whose
/// trigger bodies hold unquoted `;`, so these schemas define no triggers.
fn statements(schema: &str) -> Result<Vec<&str>, Box<dyn std::error::Error>> {
    let mut statements = Vec::new();
    let mut start = 0;
    let mut significant = false;

    for token in Tokens::new(schema, Grammar::Sqlite) {
        let token = token?;

        if token.kind() == TokenKind::Terminator {
            if significant {
                statements.push(&schema[start..token.at()]);
            }

            start = token.range().end;
            significant = false;
        } else {
            significant |= token.is_significant();
        }
    }

    if significant {
        statements.push(&schema[start..]);
    }

    Ok(statements)
}
