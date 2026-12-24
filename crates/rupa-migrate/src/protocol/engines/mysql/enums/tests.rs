use rupa_core::Value;

use super::*;
use crate::{EnumChange, EnumColumn, EnumColumnError, EnumColumnKind, LabelRename};

/// What MySQL 8.4 reports for a table with everything a column can carry.
const CREATE: &str = r"CREATE TABLE `t` (
  `id` int NOT NULL,
  `e``x` enum('it''s','b\\c','new') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'it''s' COMMENT 'has '' and \\ and DEFAULT ''it''''s''',
  `s` set('r','w','x') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'r,w',
  `ex` enum('a','b') DEFAULT (_utf8mb4'a'),
  `inv` enum('a','b') DEFAULT NULL /*!80023 INVISIBLE */,
  `g` enum('a','b') GENERATED ALWAYS AS (if((`id` = 1),_utf8mb4'a',_utf8mb4'b')) VIRTUAL COMMENT 'a',
  `ts` datetime DEFAULT CURRENT_TIMESTAMP ON UPDATE CURRENT_TIMESTAMP,
  PRIMARY KEY (`id`)
) ENGINE=InnoDB DEFAULT CHARSET=utf8mb4 COLLATE=utf8mb4_0900_ai_ci";

/// `information_schema`'s name, type and extra of the same columns.
const REPORTED: [[&str; 3]; 7] = [
    ["id", "int", ""],
    ["e`x", r"enum('it''s','b\\c','new')", ""],
    ["s", "set('r','w','x')", ""],
    ["ex", "enum('a','b')", "DEFAULT_GENERATED"],
    ["inv", "enum('a','b')", "INVISIBLE"],
    ["g", "enum('a','b')", "VIRTUAL GENERATED"],
    [
        "ts",
        "datetime",
        "DEFAULT_GENERATED on update CURRENT_TIMESTAMP",
    ],
];

fn enum_column(name: &str, before: &[&str], after: &[&str]) -> EnumColumn {
    EnumColumn {
        schema: None,
        table: "t".to_owned(),
        column: name.to_owned(),
        kind: EnumColumnKind::Enum,
        before: owned(before),
        after: owned(after),
    }
}

fn owned(labels: &[&str]) -> Vec<String> {
    labels.iter().map(|&label| label.to_owned()).collect()
}

fn set_column(name: &str, before: &[&str], after: &[&str]) -> EnumColumn {
    EnumColumn {
        kind: EnumColumnKind::Set,
        ..enum_column(name, before, after)
    }
}

/// The rows of [`COLUMNS`] for [`REPORTED`].
fn reported() -> Vec<Vec<Value>> {
    REPORTED
        .iter()
        .map(|row| {
            row.iter()
                .map(|value| Value::Text((*value).to_owned()))
                .collect()
        })
        .collect()
}

/// The statements for `column` of a table that is `create`.
fn run(
    column: &EnumColumn,
    rename: Option<(&'static str, &'static str)>,
    create: &str,
) -> Result<Vec<String>, EnumColumnError> {
    let change = EnumChange {
        columns: Vec::new(),
        rename: rename.map(|(from, to)| LabelRename { from, to }),
    };

    statements(&change, column, reported(), create)
}

#[test]
fn a_new_label_restates_the_column_and_nothing_else_of_it() {
    let added = enum_column(
        "e`x",
        &["it's", r"b\c", "new"],
        &["it's", r"b\c", "late", "new"],
    );

    assert_eq!(
        run(&added, None, CREATE).expect("the labels are as planned"),
        [
            r"ALTER TABLE `t` MODIFY COLUMN `e``x` enum('it''s','b\\c','late','new') CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'it''s' COMMENT 'has '' and \\ and DEFAULT ''it''''s'''"
        ]
    );
}

#[test]
fn a_renamed_label_takes_the_rows_and_the_default_along() {
    let renamed = enum_column("e`x", &["it's", r"b\c", "new"], &["is", r"b\c", "new"]);
    let tail = r"CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'is' COMMENT 'has '' and \\ and DEFAULT ''it''''s'''";
    let modify =
        |labels: &str| format!("ALTER TABLE `t` MODIFY COLUMN `e``x` enum({labels}) {tail}");

    assert_eq!(
        run(&renamed, Some(("it's", "is")), CREATE).expect("the labels are as planned"),
        [
            modify(r"'it''s','is','b\\c','new'"),
            "UPDATE `t` SET `e``x` = 'is', `ts` = `ts` WHERE `e``x` = 'it''s'".to_owned(),
            modify(r"'is','b\\c','new'"),
        ]
    );
}

#[test]
fn a_sets_rows_are_renamed_by_bit() {
    let renamed = set_column("s", &["r", "w", "x"], &["r", "write", "x"]);
    let tail = "CHARACTER SET utf8mb4 COLLATE utf8mb4_bin NOT NULL DEFAULT 'r,write'";

    assert_eq!(
        run(&renamed, Some(("w", "write")), CREATE).expect("the labels are as planned"),
        [
            format!("ALTER TABLE `t` MODIFY COLUMN `s` set('r','w','write','x') {tail}"),
            "UPDATE `t` SET `s` = (`s` & ~2) | 4, `ts` = `ts` WHERE `s` & 2".to_owned(),
            format!("ALTER TABLE `t` MODIFY COLUMN `s` set('r','write','x') {tail}"),
        ]
    );
}

#[test]
fn an_expression_default_an_attribute_and_a_generated_column_survive() {
    let last = |name| {
        run(
            &enum_column(name, &["a", "b"], &["z", "b"]),
            Some(("a", "z")),
            CREATE,
        )
        .expect("the labels are as planned")
        .pop()
        .expect("a statement")
    };

    assert!(last("ex").ends_with("enum('z','b') DEFAULT (_utf8mb4'z')"));
    assert!(last("inv").ends_with("enum('z','b') DEFAULT NULL /*!80023 INVISIBLE */"));
    assert!(last("g").ends_with("(if((`id` = 1),_utf8mb4'a',_utf8mb4'b')) VIRTUAL COMMENT 'a'"));
    assert!(!last("g").contains("UPDATE"));
}

#[test]
fn an_interrupted_rename_goes_on_where_it_stopped() {
    let renamed = enum_column("inv", &["a", "b"], &["z", "b"]);
    let step = |labels: &str| {
        let create = CREATE.replace("`inv` enum('a','b')", &format!("`inv` enum({labels})"));

        run(&renamed, Some(("a", "z")), &create)
            .expect("the labels are as planned")
            .len()
    };

    assert_eq!(step("'a','b'"), 3);
    assert_eq!(step("'a','z','b'"), 2);
    assert_eq!(step("'z','b'"), 0);
}

#[test]
fn a_column_that_isnt_as_planned_is_refused() {
    let refused = |column: &EnumColumn| run(column, None, CREATE).expect_err("a refusal");
    let labels = ["a", "b"];
    let after = ["a", "b", "c"];

    assert!(matches!(
        refused(&enum_column("lost", &labels, &after)),
        EnumColumnError::Missing { .. }
    ));
    assert!(matches!(
        refused(&enum_column("id", &labels, &after)),
        EnumColumnError::Type { ref found, .. } if found == "int"
    ));
    assert!(matches!(
        refused(&enum_column("s", &labels, &after)),
        EnumColumnError::Type { .. }
    ));
    assert!(matches!(
        refused(&enum_column("inv", &["b", "a"], &["b", "a", "c"])),
        EnumColumnError::Labels { ref found, .. } if *found == labels
    ));
}

#[test]
fn what_the_server_reports_and_rupa_cant_read_is_refused_as_that() {
    let added = enum_column("inv", &["a", "b"], &["a", "b", "c"]);
    let change = EnumChange {
        columns: Vec::new(),
        rename: None,
    };
    let mut rows = reported();

    for create in [
        "",
        &CREATE.replace("`inv` enum('a','b')", "`inv` enum('a',b)"),
    ] {
        assert_eq!(
            run(&added, None, create),
            Err(EnumColumnError::Definition {
                table: "t".to_owned(),
                column: "inv".to_owned(),
            }),
            "{create}"
        );
    }

    rows[6][2] = Value::I64(1);

    assert_eq!(
        statements(&change, &added, rows, CREATE),
        Err(EnumColumnError::Description {
            table: "t".to_owned(),
        }),
        "the row of another column, which the update may have to keep"
    );
}

#[test]
fn a_full_set_takes_no_label_and_no_rename() {
    let labels: Vec<_> = (0..64).map(|at| format!("l{at}")).collect();
    let labels: Vec<&str> = labels.iter().map(String::as_str).collect();
    let list: Vec<_> = labels.iter().map(|label| format!("'{label}'")).collect();
    let create = CREATE.replace("'r','w','x'", &list.join(","));
    let mut more = labels.clone();
    let mut renamed = labels.clone();

    more.push("new");
    renamed[3] = "new";

    for (after, rename) in [(more, None), (renamed, Some(("l3", "new")))] {
        assert!(matches!(
            run(&set_column("s", &labels, &after), rename, &create),
            Err(EnumColumnError::Full { ref label, .. }) if label == "new"
        ));
    }
}

#[test]
fn foreign_keys_are_closed_once_both_of_their_columns_change() {
    let key = |names: [&str; 6]| names.map(|name| Value::Text(name.to_owned())).to_vec();
    let child = key(["app", "drafts", "state", "app", "Jobs", "state"]);
    let parent = key(["app", "jobs", "state", "app", "drafts", "state"]);

    assert!(are_closed(&[]));
    assert!(are_closed(&[child.clone(), parent.clone()]));
    assert!(!are_closed(&[child]));
    assert!(!are_closed(&[parent]));
}
