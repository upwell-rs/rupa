//! The default that is the current date and time: `ColumnDefault::Now`.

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
