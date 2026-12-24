//! The default that is the current date and time: `ColumnDefault::Now`, and
//! the raw SQL for it.

use rupa_core::DialectId;
use rupa_core::schema::ColumnType;

/// The parenthesized expression that is now in a `ty` column on `dialect`;
/// `None` if a value of `ty` is no date or time.
///
/// It is UTC with the precision of the column. `CURRENT_TIMESTAMP` is not on
/// two dialects: MySQL's is in the session's time zone, as is PostgreSQL's
/// once it is stored without one. SQLite stores text, and compares it as
/// text, so it writes what `rupa_core::chrono_text` formats bound values as:
/// always six fractional digits, of which SQLite's `%f` gives three.
pub(super) const fn default(ty: ColumnType, dialect: DialectId) -> Option<&'static str> {
    Some(match (ty, dialect) {
        (ColumnType::TimestampTz, DialectId::Postgres) => "(now())",
        (ColumnType::Timestamp, DialectId::Postgres) => "(now() AT TIME ZONE 'UTC')",
        (ColumnType::Date, DialectId::Postgres) => "((now() AT TIME ZONE 'UTC')::date)",
        (ColumnType::Time, DialectId::Postgres) => "((now() AT TIME ZONE 'UTC')::time)",
        (ColumnType::TimestampTz | ColumnType::Timestamp, DialectId::MySql) => "(utc_timestamp(6))",
        (ColumnType::Date, DialectId::MySql) => "(utc_date())",
        (ColumnType::Time, DialectId::MySql) => "(utc_time(6))",
        (ColumnType::TimestampTz, _) => "(strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))",
        (ColumnType::Timestamp, _) => "(strftime('%Y-%m-%dT%H:%M:%f000', 'now'))",
        (ColumnType::Date, _) => "(date('now'))",
        (ColumnType::Time, _) => "(strftime('%H:%M:%f000', 'now'))",
        _ => return None,
    })
}

/// Whether `sql` is a current time keyword whose text doesn't fit a `ty`
/// column on SQLite. It writes `CURRENT_TIMESTAMP` as `2026-12-24 10:33:45`,
/// `CURRENT_TIME` as `10:33:45` and `CURRENT_DATE` as `2026-12-24`, none of
/// which is how a timestamp or a time is bound; only the last is how a date
/// is. Case, spaces and parentheses around the keyword make no difference.
pub(super) fn is_raw(ty: ColumnType, sql: &str) -> bool {
    let misfits: &[&str] = match ty {
        ColumnType::TimestampTz | ColumnType::Timestamp | ColumnType::Time => {
            &["CURRENT_TIMESTAMP", "CURRENT_TIME", "CURRENT_DATE"]
        }
        ColumnType::Date => &["CURRENT_TIMESTAMP", "CURRENT_TIME"],
        _ => return false,
    };
    let mut sql = sql.trim();

    while let Some(inner) = sql.strip_prefix('(').and_then(|sql| sql.strip_suffix(')')) {
        sql = inner.trim();
    }

    misfits.iter().any(|word| sql.eq_ignore_ascii_case(word))
}
