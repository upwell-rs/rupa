//! Keys and constraints that statements add, rename and drop.

use super::{fold, folded, refusal, table};
use crate::{DatabaseSchema, FoldErrorKind};

/// How many foreign keys table `name` has.
fn foreign_keys(schema: &DatabaseSchema, name: &str) -> usize {
    table(schema, name).foreign_keys.len()
}

#[test]
fn a_table_references_itself_with_public_and_without() {
    let schema = folded(
        "CREATE TABLE users (id int PRIMARY KEY, parent int REFERENCES public.users);
         CREATE TABLE public.teams (id int PRIMARY KEY, parent int REFERENCES teams);",
    );

    assert_eq!(table(&schema, "users").foreign_keys[0].references, ["id"]);
    assert_eq!(table(&schema, "teams").foreign_keys[0].references, ["id"]);
}

#[test]
fn a_column_added_if_missing_references_what_exists() {
    let refused = refusal(&[
        "CREATE TABLE teams (id int PRIMARY KEY); CREATE TABLE users (id int); DROP TABLE teams",
        "ALTER TABLE users ADD COLUMN IF NOT EXISTS team int REFERENCES teams",
    ]);

    assert!(
        matches!(*refused.kind, FoldErrorKind::Dropped { .. }),
        "{refused:?}"
    );
}

#[test]
fn keys_an_added_column_is_written_with_are_one() {
    for (alter, uniques) in [
        ("ALTER TABLE t ADD COLUMN code text PRIMARY KEY UNIQUE", 0),
        (
            "ALTER TABLE t ADD COLUMN IF NOT EXISTS code text UNIQUE PRIMARY KEY",
            0,
        ),
        (
            "ALTER TABLE t ADD COLUMN code text UNIQUE, ADD PRIMARY KEY (code)",
            1,
        ),
    ] {
        let schema = fold(&["CREATE TABLE t (id int)", alter]).expect("the script folds");
        let added = table(&schema, "t");

        assert_eq!(added.primary_key, ["code"], "{alter}");
        assert_eq!(added.uniques.len(), uniques, "{alter}");
    }
}

#[test]
fn constraints_of_every_kind_share_their_names() {
    let known = "CREATE TABLE a (id int PRIMARY KEY);
                 CREATE TABLE b (a int, CONSTRAINT fk FOREIGN KEY (a) REFERENCES a,
                     CONSTRAINT positive CHECK (a > 0));
                 CREATE INDEX i ON b (a); CREATE INDEX j ON b (a)";

    for alter in [
        "ALTER TABLE b ADD CONSTRAINT fk FOREIGN KEY (a) REFERENCES a",
        "ALTER TABLE b ADD CONSTRAINT fk CHECK (a > 1)",
        "ALTER TABLE b ADD CONSTRAINT positive FOREIGN KEY (a) REFERENCES a",
        "ALTER TABLE b RENAME CONSTRAINT positive TO fk",
        "ALTER INDEX i RENAME TO j",
    ] {
        let refused = refusal(&[known, alter]);

        assert!(
            matches!(*refused.kind, FoldErrorKind::Exists { .. }),
            "{alter}: {refused:?}"
        );
    }
}

#[test]
fn a_foreign_key_goes_with_the_key_or_index_it_rests_on() {
    for (known, drop) in [
        (
            "CREATE TABLE a (id int); CREATE UNIQUE INDEX i ON a (id)",
            "DROP INDEX i CASCADE",
        ),
        (
            "CREATE TABLE a (id int CONSTRAINT u UNIQUE)",
            "ALTER TABLE a DROP CONSTRAINT u CASCADE",
        ),
        (
            "CREATE TABLE a (id int, x int, UNIQUE (id) INCLUDE (x))",
            "ALTER TABLE a DROP COLUMN x CASCADE",
        ),
    ] {
        let schema = fold(&[known, "CREATE TABLE b (a int REFERENCES a (id))", drop])
            .unwrap_or_else(|error| panic!("{error}"));

        assert_eq!(foreign_keys(&schema, "b"), 0, "{drop}");
    }
}

#[test]
fn which_of_two_keys_a_foreign_key_rests_on_isnt_guessed() {
    for (known, drop) in [
        (
            "CREATE TABLE a (id int CONSTRAINT p PRIMARY KEY);
             ALTER TABLE a ADD CONSTRAINT u UNIQUE (id)",
            "ALTER TABLE a DROP CONSTRAINT p CASCADE",
        ),
        (
            "CREATE TABLE a (id int); CREATE UNIQUE INDEX i ON a (id);
             ALTER TABLE a ADD CONSTRAINT u UNIQUE (id)",
            "ALTER TABLE a DROP CONSTRAINT u CASCADE",
        ),
    ] {
        let refused = refusal(&[known, "CREATE TABLE b (a int REFERENCES a (id))", drop]);

        assert!(
            matches!(*refused.kind, FoldErrorKind::Unreadable),
            "{drop}: {refused:?}"
        );
        assert!(fold(&[known, drop]).is_ok(), "{drop}");
    }
}
