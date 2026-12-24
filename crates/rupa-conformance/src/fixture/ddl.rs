//! The schema of the conformance entities, as each engine writes it.

/// Postgres schema for the conformance entities. Drops and recreates.
pub const POSTGRES_DDL: &str = concat!(
    include_str!("postgres.sql"),
    include_str!("../enum_fixture/postgres.sql"),
    include_str!("../composite_fixture/postgres.sql"),
    include_str!("../array_fixture/postgres.sql"),
    include_str!("../set_fixture/postgres.sql"),
    include_str!("../nested_fixture/postgres.sql")
);

/// MySQL schema (the `conformance` database). A binary collation gives
/// Postgres-like (case- and accent-sensitive) text comparison and `LIKE`.
/// The length check is named: the pooled harness re-runs this DDL through
/// cached prepared statements, and MySQL loses an unnamed check's generated
/// name when such a statement runs again (error 1059).
pub const MYSQL_DDL: &str = concat!(
    include_str!("mysql.sql"),
    include_str!("../enum_fixture/mysql.sql"),
    include_str!("../set_fixture/mysql.sql"),
    include_str!("../nested_fixture/mysql.sql")
);

/// Attaches the `conformance` schema and enforces foreign keys, as the
/// pools do by default; run once per SQLite connection.
pub const SQLITE_ATTACH: &str =
    "PRAGMA foreign_keys = ON; ATTACH DATABASE ':memory:' AS conformance;";

/// SQLite schema (in the attached `conformance` database). Drops and
/// recreates, referencing tables first.
pub const SQLITE_DDL: &str = concat!(
    include_str!("sqlite.sql"),
    include_str!("../enum_fixture/sqlite.sql"),
    include_str!("../set_fixture/sqlite.sql"),
    include_str!("../nested_fixture/sqlite.sql")
);
