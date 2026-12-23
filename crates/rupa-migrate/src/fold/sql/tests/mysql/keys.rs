//! Foreign keys with the indexes made for them, and what is numbered.

use super::*;

const P: &str = "CREATE TABLE p (id INT PRIMARY KEY, x INT, UNIQUE (id, x));";

/// The indexes of `c` after `CREATE TABLE c (body)` and `then`.
fn made(body: &str, then: &str) -> Vec<String> {
    indexes(
        &folded(&format!("{P}\nCREATE TABLE c ({body});\n{then}")),
        "c",
    )
}

#[test]
fn a_foreign_key_makes_an_index_unless_one_serves() {
    for (keys, expected) in [
        ("FOREIGN KEY (a) REFERENCES p (id)", &["a (a)"][..]),
        (
            "CONSTRAINT f FOREIGN KEY i (a) REFERENCES p (id)",
            &["f (a)"],
        ),
        ("FOREIGN KEY i (a) REFERENCES p (id)", &["i (a)"]),
        (
            "FOREIGN KEY (a) REFERENCES p (id), KEY k (a, b)",
            &["k (a, b)"],
        ),
        (
            "FOREIGN KEY (a) REFERENCES p (id), KEY k (b, a)",
            &["a (a)", "k (b, a)"],
        ),
        (
            "FOREIGN KEY (a) REFERENCES p (id), KEY k (a DESC)",
            &["a (a)", "k (a)"],
        ),
        (
            "FOREIGN KEY (a) REFERENCES p (id), KEY k (a, b DESC)",
            &["k (a, b)"],
        ),
        ("FOREIGN KEY (a) REFERENCES p (id), PRIMARY KEY (a, b)", &[]),
        (
            "FOREIGN KEY (a) REFERENCES p (id), FOREIGN KEY (a, b) REFERENCES p (id, x)",
            &["a (a, b)"],
        ),
        (
            "FOREIGN KEY (a, b) REFERENCES p (id, x), FOREIGN KEY (a) REFERENCES p (id)",
            &["a (a, b)"],
        ),
    ] {
        assert_eq!(
            made(&format!("a INT, b INT, {keys}"), ""),
            expected,
            "{keys}"
        );
    }
}

#[test]
fn a_made_index_gives_way_to_a_written_one() {
    let key = "a INT, b INT, FOREIGN KEY (a) REFERENCES p (id)";

    for (then, expected) in [
        ("CREATE INDEX a ON c (a)", &["a (a)"][..]),
        ("ALTER TABLE c ADD INDEX (a, b)", &["a (a, b)"]),
        ("ALTER TABLE c ADD INDEX z (a, b)", &["z (a, b)"]),
        ("ALTER TABLE c DROP FOREIGN KEY c_ibfk_1", &["a (a)"]),
        (
            "ALTER TABLE c DROP FOREIGN KEY c_ibfk_1, ADD KEY z (a)",
            &["z (a)"],
        ),
        (
            "ALTER TABLE c RENAME INDEX a TO own; ALTER TABLE c ADD KEY z (a)",
            &["own (a)", "z (a)"],
        ),
        (
            "CREATE TABLE d LIKE c; DROP TABLE c; RENAME TABLE d TO c; ALTER TABLE c ADD KEY z (a)",
            &["z (a)"],
        ),
    ] {
        assert_eq!(made(key, then), expected, "{then}");
    }
}

#[test]
fn foreign_keys_are_numbered_from_the_highest_before() {
    let schema = folded(&format!(
        "{P}\nCREATE TABLE c (a INT, CONSTRAINT c_ibfk_7 FOREIGN KEY (a) REFERENCES p (id), FOREIGN KEY (a) REFERENCES p (id));\n\
         ALTER TABLE c DROP FOREIGN KEY c_ibfk_7, ADD FOREIGN KEY (a) REFERENCES p (id);\n\
         ALTER TABLE c ADD CONSTRAINT c_ibfk_x FOREIGN KEY (a) REFERENCES p (id);\n\
         RENAME TABLE c TO d, p TO q"
    ));

    assert_eq!(
        foreign_keys(&schema, "d"),
        ["d_ibfk_1", "d_ibfk_8", "d_ibfk_x"]
    );
    assert!(
        table(&schema, "d")
            .foreign_keys
            .iter()
            .all(|own| own.table == "q")
    );
}

#[test]
fn checks_are_numbered_and_renamed_with_their_table() {
    let before = "CREATE TABLE t (a INT CHECK (a > 1), b INT, CHECK (a < b), CONSTRAINT own CHECK (b > 1));\n\
         ALTER TABLE t DROP CHECK t_chk_2, ADD CHECK (b < 9);\nALTER TABLE t RENAME u";

    folded(&format!(
        "{before};\nALTER TABLE u DROP CHECK u_chk_1, DROP CHECK u_chk_3, DROP CONSTRAINT own"
    ));

    let refused = refusal(&format!("{before};\nALTER TABLE u DROP CHECK t_chk_1"));

    assert!(
        matches!(*refused.kind, FoldErrorKind::Unknown { .. }),
        "{refused:?}"
    );
}

#[test]
fn a_check_goes_with_its_only_column() {
    let refused = refusal(
        "CREATE TABLE t (`a` INT, b INT, CONSTRAINT own CHECK (`a` > 1));\n\
         ALTER TABLE t DROP COLUMN a;\nALTER TABLE t DROP CHECK own",
    );

    assert!(
        matches!(*refused.kind, FoldErrorKind::Dropped { .. }),
        "{refused:?}"
    );
}

#[test]
fn a_constraint_is_dropped_whatever_it_is() {
    let schema = folded(&format!(
        "{P}\nCREATE TABLE c (a INT, b INT, CONSTRAINT f FOREIGN KEY (a) REFERENCES p (id), CONSTRAINT u UNIQUE (b), CONSTRAINT k CHECK (b > 1));\n\
         ALTER TABLE c DROP CONSTRAINT f, DROP CONSTRAINT U, DROP CONSTRAINT k"
    ));

    assert_eq!(foreign_keys(&schema, "c"), [""; 0]);
    assert_eq!(indexes(&schema, "c"), ["f (a)"]);
}

#[test]
fn keys_spell_a_column_as_its_table_does() {
    let schema = folded(
        "CREATE TABLE p (Id INT, PRIMARY KEY (ID));\n\
         CREATE TABLE c (Own INT, PRIMARY KEY (own), FOREIGN KEY (OWN) REFERENCES p (id))",
    );
    let key = &table(&schema, "c").foreign_keys[0];

    assert_eq!(table(&schema, "p").primary_key, ["Id"]);
    assert_eq!(
        (&*key.columns, &*key.references),
        (&["Own".to_owned()][..], &["Id".to_owned()][..])
    );
}

#[test]
fn a_foreign_key_that_needs_no_index_may_be_named_like_one() {
    let key = "FOREIGN KEY (a) REFERENCES p (id)";

    for (keys, then, expected) in [
        (
            "KEY f (a)",
            format!("ADD CONSTRAINT f {key}"),
            &["f (a)"][..],
        ),
        (
            "KEY f (a, b)",
            format!("ADD CONSTRAINT f {key}"),
            &["f (a, b)"],
        ),
        (
            "KEY f (b), KEY g (a)",
            format!("ADD CONSTRAINT f {key}"),
            &["f (b)", "g (a)"],
        ),
        (
            "KEY f (a)",
            "ADD FOREIGN KEY f (a) REFERENCES p (id)".to_owned(),
            &["f (a)"],
        ),
        (
            "KEY f (b)",
            format!("ADD FOREIGN KEY (a, b) REFERENCES p (id, x), ADD CONSTRAINT f {key}"),
            &["a (a, b)", "f (b)"],
        ),
        (
            "KEY f (b)",
            format!("ADD CONSTRAINT f {key}, ADD FOREIGN KEY (a, b) REFERENCES p (id, x)"),
            &["a (a, b)", "f (b)"],
        ),
        (
            "KEY f (b)",
            format!("ADD CONSTRAINT f {key}, ADD CONSTRAINT g {key}"),
            &["f (b)", "g (a)"],
        ),
        (
            "KEY z (b)",
            format!("ADD CONSTRAINT f {key}, ADD KEY f (a, b)"),
            &["f (a, b)", "z (b)"],
        ),
    ] {
        assert_eq!(
            made(
                &format!("a INT, b INT, {keys}"),
                &format!("ALTER TABLE c {then}")
            ),
            expected,
            "{keys}: {then}"
        );
    }
}

#[test]
fn a_foreign_key_whose_index_is_made_needs_a_name_of_its_own() {
    for keys in ["KEY f (b)", "KEY f (a DESC)"] {
        let refused = refusal(&format!(
            "{P}\nCREATE TABLE c (a INT, b INT, {keys});\n\
             ALTER TABLE c ADD CONSTRAINT f FOREIGN KEY (a) REFERENCES p (id)"
        ));

        assert!(
            matches!(*refused.kind, FoldErrorKind::Exists { .. }),
            "{keys}: {refused:?}"
        );
    }
}

#[test]
fn numbers_go_on_from_zero_after_the_last_one() {
    for (last, next) in [
        ("4294967294", ["4294967295", "0"]),
        ("4294967295", ["0", "1"]),
        ("4294967296", ["1", "2"]),
        ("99999999999", ["1215752192", "1215752193"]),
        ("999999999999999999999999999999", ["0", "1"]),
    ] {
        for (kind, key) in [
            ("ibfk", "FOREIGN KEY (a) REFERENCES p (id)"),
            ("chk", "CHECK (a > 1)"),
        ] {
            let [first, second] = next.map(|number| format!("t_{kind}_{number}"));

            folded(&format!(
                "{P}\nCREATE TABLE t (a INT, CONSTRAINT t_{kind}_{last} {key});\n\
                 ALTER TABLE t ADD {key}, ADD {key};\n\
                 ALTER TABLE t DROP CONSTRAINT {first}, DROP CONSTRAINT {second}"
            ));
        }
    }
}

#[test]
fn a_number_that_comes_again_is_taken() {
    let refused = refusal(
        "CREATE TABLE t (a INT, CONSTRAINT t_chk_4294967295 CHECK (a > 1));\n\
         ALTER TABLE t ADD CHECK (a > 2);\nALTER TABLE t ADD CHECK (a > 3)",
    );

    assert!(
        matches!(*refused.kind, FoldErrorKind::Exists { .. }),
        "{refused:?}"
    );
}
