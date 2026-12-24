//! Tables, the types of their columns, and what documents them.

use super::*;

/// The types of the columns of table `name`, as SQLite reports them.
fn declared<'s>(schema: &'s DatabaseSchema, name: &str) -> Vec<&'s str> {
    table(schema, name)
        .columns
        .iter()
        .map(|column| column.declared.as_str())
        .collect()
}

#[test]
fn a_type_is_reported_as_it_is_written() {
    let schema = folded(
        "CREATE TABLE t (a integer, b Integer (5), c varchar( 10 ), d unsigned  big int,
             e \"text\", f [My Type], g decimal(10, /* two */ 2) NOT NULL)",
    );

    assert_eq!(
        declared(&schema, "t"),
        [
            "INTEGER",
            "Integer (5)",
            "varchar( 10 )",
            "unsigned  big int",
            "TEXT",
            "My Type",
            "decimal(10, /* two */ 2)"
        ]
    );
}

#[test]
fn a_column_without_a_type_is_refused() {
    assert_unreadable(
        "CREATE TABLE t (a INT)",
        &[
            "CREATE TABLE u (a)",
            "CREATE TABLE u (a INT, b)",
            "CREATE TABLE u (a PRIMARY KEY)",
            "CREATE TABLE u (a DEFAULT 1)",
            "CREATE TABLE u (a INT, b AS (a + 1))",
            "ALTER TABLE t ADD COLUMN b",
            "ALTER TABLE t ADD b NOT NULL",
        ],
    );
}

#[test]
fn an_integer_primary_key_is_an_identity() {
    for key in [
        "a INTEGER PRIMARY KEY",
        "a INTEGER PRIMARY KEY AUTOINCREMENT",
        "a integer NOT NULL PRIMARY KEY ASC ON CONFLICT FAIL AUTOINCREMENT",
        "a INTEGER, PRIMARY KEY (a)",
        "a INTEGER, PRIMARY KEY (\"A\" DESC)",
        "a INTEGER, PRIMARY KEY (a AUTOINCREMENT)",
        "a INTEGER, CONSTRAINT pk PRIMARY KEY (a)",
    ] {
        let schema = folded(&format!("CREATE TABLE t ({key})"));

        assert_eq!(supplied(&schema, "t"), [Some(Supplied::Identity)], "{key}");
        assert_eq!(table(&schema, "t").primary_key, ["a"], "{key}");
    }
}

#[test]
fn any_other_primary_key_is_none() {
    for table_of in [
        "(a INT PRIMARY KEY)",
        "(a INTEGER PRIMARY KEY DESC)",
        "(a INTEGER(8) PRIMARY KEY)",
        "(a BIGINT PRIMARY KEY)",
        "(a INTEGER PRIMARY KEY) WITHOUT ROWID",
        "(a INTEGER PRIMARY KEY) STRICT, WITHOUT ROWID",
    ] {
        let schema = folded(&format!("CREATE TABLE t {table_of}"));

        assert_eq!(supplied(&schema, "t"), [None], "{table_of}");
        assert_eq!(table(&schema, "t").primary_key, ["a"], "{table_of}");
        assert!(!table(&schema, "t").columns[0].nullable, "{table_of}");
    }
}

#[test]
fn a_default_of_null_supplies_nothing() {
    let schema = folded(
        "CREATE TABLE t (a INT DEFAULT NULL, b INT DEFAULT (NULL), c INT DEFAULT ( ( null ) ),
             d INT DEFAULT 1 DEFAULT NULL, e INT DEFAULT 'NULL', f INT DEFAULT -1, g INT DEFAULT (1),
             h INT DEFAULT (/* no */ NULL))",
    );
    let default = Some(Supplied::Default);

    assert_eq!(
        supplied(&schema, "t"),
        [None, None, None, None, default, default, default, default]
    );
}

#[test]
fn main_is_the_schema_of_every_other_name() {
    let schema = folded(
        "CREATE TABLE main.t (a INT); CREATE INDEX MAIN.i ON t (a);
         ALTER TABLE t ADD b INT; DROP INDEX i; ALTER TABLE \"Main\".T RENAME TO u",
    );

    assert_eq!(columns(&schema, "u"), ["a", "b"]);
    assert_eq!(table(&schema, "u").schema, None);
    assert_eq!(table(&schema, "u").indexes, []);
}

#[test]
fn a_temporary_table_hides_the_table_of_its_name() {
    let schema = folded(
        "CREATE TABLE t (a INT);
         CREATE TEMP TABLE t (b INT);
         CREATE INDEX temp.i ON t (b);
         ALTER TABLE t ADD c INT;
         ALTER TABLE main.t ADD d INT;
         DROP TABLE t;
         ALTER TABLE t ADD e INT;
         CREATE TEMPORARY VIEW v AS SELECT 1;
         CREATE TABLE temp.kept (a INT)",
    );

    assert_eq!(columns(&schema, "t"), ["a", "d", "e"]);
    assert_eq!(schema.tables.len(), 1);
}

#[test]
fn comments_document_what_they_stand_by() {
    let schema = folded(
        "-- The header.

         -- Who writes.
         CREATE TABLE writers (
             -- The key.
             id INTEGER PRIMARY KEY, -- never reused
             name TEXT /* a block */
         );
         -- Where they live.
         ALTER TABLE writers ADD COLUMN city TEXT; -- or lived
         -- Not this.
         ALTER TABLE writers
             -- How old.
             ADD COLUMN age INT;",
    );
    let writers = table(&schema, "writers");
    let docs: Vec<_> = writers
        .columns
        .iter()
        .map(|column| column.docs.as_deref())
        .collect();

    assert_eq!(writers.docs.as_deref(), Some("Who writes."));
    assert_eq!(
        docs,
        [
            Some("The key.\nnever reused"),
            None,
            Some("Where they live.\nor lived"),
            Some("How old.")
        ]
    );
}
