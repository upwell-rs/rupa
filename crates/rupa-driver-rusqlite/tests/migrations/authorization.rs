use rupa::migrate::sync::Session;
use rupa::migrate::{Catalog, Error, RunError, VersionScheme};
use rupa_conformance::migrations::fixture::body;

use super::memory_runner;

#[test]
fn ordinary_indexes_can_be_created_and_dropped() {
    let entries = [body(
        "1",
        "CREATE TABLE notes(title TEXT); INSERT INTO notes VALUES ('a'); CREATE UNIQUE INDEX notes_title ON notes(title); REINDEX notes_title; DROP INDEX notes_title;",
    )];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    let mut connection = memory_runner();

    connection
        .apply(&catalog)
        .expect("SQLite authorizes CREATE INDEX as a reindex of the new index");
}

#[test]
fn columns_can_be_added_renamed_and_dropped() {
    let entries = [body(
        "1",
        "CREATE TABLE notes(title TEXT); ALTER TABLE notes ADD COLUMN slug TEXT; ALTER TABLE notes RENAME COLUMN slug TO path; ALTER TABLE notes DROP COLUMN path;",
    )];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    let mut connection = memory_runner();

    connection
        .apply(&catalog)
        .expect("SQLite authorizes DROP COLUMN with the column where the database usually is");
}

#[test]
fn a_checked_column_can_be_added_to_a_user_table() {
    let entries = [body(
        "1",
        "CREATE TABLE notes(id INTEGER); INSERT INTO notes VALUES (1); ALTER TABLE notes ADD COLUMN tag BLOB CHECK (length(tag) = 2);",
    )];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    let mut connection = memory_runner();

    connection
        .apply(&catalog)
        .expect("SQLite quick-checks the altered table only");
}

#[test]
fn number_like_quick_check_arguments_are_refused() {
    let scripts = [
        "CREATE TABLE marker(id INTEGER); PRAGMA main.quick_check(1.5);",
        "CREATE TABLE marker(id INTEGER); PRAGMA main.quick_check(1e0);",
        "CREATE TABLE marker(id INTEGER); PRAGMA main.quick_check(+1.5);",
        "CREATE TABLE marker(id INTEGER); PRAGMA main.quick_check(-1.5);",
        "CREATE TABLE marker(id INTEGER); PRAGMA main.quick_check(0x1A);",
    ];

    for sql in scripts {
        let entries = [body("1", sql)];
        let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

        let mut connection = memory_runner();

        assert!(
            connection.apply(&catalog).is_err(),
            "{sql}: a number checks the whole database"
        );
        assert!(connection.history().expect("history").is_empty(), "{sql}");
    }
}

#[test]
fn a_checked_column_cannot_be_added_to_a_table_whose_name_starts_with_a_digit() {
    let entries = [body(
        "1",
        "CREATE TABLE \"1abc\"(id INTEGER); ALTER TABLE \"1abc\" ADD COLUMN tag BLOB CHECK (length(tag) = 2);",
    )];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    let mut connection = memory_runner();

    assert!(
        connection.apply(&catalog).is_err(),
        "the authorizer cannot tell the table name 1abc from an error limit"
    );
}

#[test]
fn user_sql_cannot_corrupt_framework_autoincrement_sequences() {
    let corrupt = [body(
        "1",
        "UPDATE sqlite_sequence SET seq = 9223372036854775807 WHERE name = '_rupa_migrations';",
    )];
    let valid = [body(
        "1",
        "CREATE TABLE user_rows(id INTEGER PRIMARY KEY AUTOINCREMENT); INSERT INTO user_rows DEFAULT VALUES;",
    )];

    let mut connection = memory_runner();

    assert!(
        connection
            .apply(&Catalog::new("primary", VersionScheme::Numbered, &corrupt).expect("catalog"))
            .is_err()
    );
    connection
        .apply(&Catalog::new("primary", VersionScheme::Numbered, &valid).expect("catalog"))
        .expect("internal sequences and user AUTOINCREMENT remain usable");
    assert_eq!(
        connection
            .connection()
            .query_row("SELECT id FROM user_rows", [], |r| r.get::<_, i64>(0))
            .expect("generated ID"),
        1
    );
}

#[test]
fn internal_sequence_names_cannot_be_reassigned_and_user_autoincrement_tables_can_be_dropped() {
    let corrupt = [body(
        "1",
        "UPDATE sqlite_sequence SET name = 'stolen' WHERE name = '_rupa_migrations';",
    )];
    let valid = [body(
        "1",
        "CREATE TABLE disposable(id INTEGER PRIMARY KEY AUTOINCREMENT); INSERT INTO disposable DEFAULT VALUES; DROP TABLE disposable;",
    )];

    let mut connection = memory_runner();

    assert!(
        connection
            .apply(&Catalog::new("primary", VersionScheme::Numbered, &corrupt).expect("catalog"))
            .is_err()
    );
    connection
        .apply(&Catalog::new("primary", VersionScheme::Numbered, &valid).expect("catalog"))
        .expect("ordinary AUTOINCREMENT DDL");
}

#[test]
fn migration_support_does_not_make_native_transaction_methods_ambiguous() {
    use rupa::sync::{Transaction as _, Transactional as _};

    let connection = memory_runner();

    let transaction = connection.begin().expect("ordinary native transaction");
    transaction.rollback().expect("ordinary native rollback");
}

#[test]
fn triggers_and_views_over_reserved_tables_are_rolled_back() {
    let scripts = [
        (
            "CREATE TABLE users(id INTEGER); CREATE TRIGGER tg AFTER INSERT ON users BEGIN UPDATE '_rupa_migrations' SET owner = NULL; END;",
            "tg",
        ),
        (
            "CREATE TABLE users(id INTEGER); CREATE VIEW leak AS SELECT * FROM '_rupa_migrations';",
            "leak",
        ),
    ];

    for (sql, object) in scripts {
        let entries = [body("1", sql)];
        let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

        let mut connection = memory_runner();
        let result = connection.apply(&catalog);

        assert!(
            matches!(
                &result,
                Err(RunError::Infrastructure {
                    source: Error::ReservedReference(name),
                    ..
                }) if name == object
            ),
            "{sql}: {result:?}"
        );
        assert!(connection.history().expect("history").is_empty(), "{sql}");
        assert_eq!(
            connection
                .connection()
                .query_row(
                    "SELECT count(*) FROM sqlite_schema WHERE name IN ('users', 'tg', 'leak')",
                    [],
                    |row| row.get::<_, i64>(0),
                )
                .expect("schema inspection"),
            0,
            "{sql}: the body rolled back"
        );
    }
}

#[test]
fn triggers_and_views_over_user_tables_commit() {
    let entries = [body(
        "1",
        "CREATE TABLE users(id INTEGER, note TEXT); CREATE TRIGGER tg AFTER INSERT ON users BEGIN UPDATE users SET note = 'rupa_' WHERE id = NEW.id; END; CREATE VIEW named AS SELECT id FROM users;",
    )];
    let catalog = Catalog::new("primary", VersionScheme::Numbered, &entries).expect("catalog");

    let mut connection = memory_runner();

    connection
        .apply(&catalog)
        .expect("a trigger and a view over user tables");
}
