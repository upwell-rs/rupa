//! `ALTER TABLE`, and what it does to the rest of the schema.

use super::*;

const TABLES: &str = "
    CREATE TABLE p (id INTEGER PRIMARY KEY, code INT UNIQUE, spare INT CHECK (spare > 0));
    CREATE TABLE c (p INT REFERENCES p, code INT REFERENCES P (code), n INT, m INT AS (n * 2));
    CREATE INDEX c_n ON c (n, abs(n)) WHERE n > 1;
    CREATE INDEX c_code ON c (abs(\"code\"))";

/// The schema `script` leaves behind after [`TABLES`].
fn altered(script: &str) -> DatabaseSchema {
    folded(&format!("{TABLES};{script}"))
}

#[test]
fn a_renamed_table_takes_its_foreign_keys_and_indexes_along() {
    let schema = altered("ALTER TABLE p RENAME TO q; ALTER TABLE c RENAME TO 'd'");

    assert_eq!(
        foreign_keys(&schema, "d"),
        ["p -> q (id)", "code -> q (code)"]
    );
    assert_eq!(table(&schema, "d").indexes.len(), 2);
}

#[test]
fn a_renamed_column_is_renamed_wherever_it_is_named() {
    let schema = altered(
        "ALTER TABLE p RENAME code TO tag; ALTER TABLE c RENAME COLUMN N TO \"of it\";
         ALTER TABLE c DROP COLUMN m; DROP INDEX c_n; ALTER TABLE c DROP \"Of It\"",
    );
    let kept = altered("ALTER TABLE c RENAME COLUMN n TO size");
    let index = &table(&kept, "c").indexes[0];

    assert_eq!(foreign_keys(&schema, "c")[1], "code -> p (tag)");
    assert_eq!(columns(&schema, "c"), ["p", "code"]);
    assert_eq!(index.predicate.as_deref(), Some("size > 1"));
    assert_eq!(index.parts[0].column(), Some("size"));
}

#[test]
fn a_column_in_use_isnt_dropped() {
    for (sql, user) in [
        ("ALTER TABLE p DROP id", "table `p`"),
        ("ALTER TABLE p DROP COLUMN CODE", "table `p`"),
        ("ALTER TABLE c DROP COLUMN code", "index `c_code`"),
        ("DROP INDEX c_n; ALTER TABLE c DROP n", "`m`"),
    ] {
        let refused = refusal(&format!("{TABLES};{sql}"));

        assert!(
            matches!(*refused.kind, FoldErrorKind::InUse { .. }),
            "{sql}: {refused:?}"
        );
        assert!(refused.to_string().contains(user), "{sql}: {refused}");
    }

    let schema = altered("ALTER TABLE p DROP spare; ALTER TABLE c DROP COLUMN p");

    assert_eq!(columns(&schema, "p"), ["id", "code"]);
    assert_eq!(foreign_keys(&schema, "c"), ["code -> p (code)"]);
}

#[test]
fn an_added_column_has_what_it_is_written_with() {
    let schema = altered(
        "ALTER TABLE c ADD own INT NOT NULL DEFAULT 1 REFERENCES p ON INSERT CASCADE ON DELETE CASCADE CHECK (own > 0)",
    );
    let added = &table(&schema, "c").columns[4];

    assert_eq!((added.name.as_str(), added.nullable), ("own", false));
    assert_eq!(added.supplied, Some(Supplied::Default));
    assert_eq!(foreign_keys(&schema, "c")[2], "own -> p (id)");
}
