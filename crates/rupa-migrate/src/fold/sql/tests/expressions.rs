//! What a dropped or renamed column does to the expressions of its table, and
//! comments inside them.

use super::{folded, refusal, table};
use crate::DatabaseIndexPart;

/// The names of the columns `script` leaves in table `t`.
fn columns(script: &str) -> Vec<String> {
    table(&folded(script), "t")
        .columns
        .iter()
        .map(|column| column.name.clone())
        .collect()
}

#[test]
fn a_dropped_column_takes_only_the_columns_computed_from_it() {
    let cases = [
        ("at", "made AT TIME ZONE 'utc'", true),
        ("date", "made > date '2020-01-01'", true),
        ("days", "make_interval(days => 5)", true),
        ("time", "made::time with time zone", true),
        ("zip", "(home).zip", true),
        ("date", "made > date", false),
        ("zip", "(home).zip || zip", false),
    ];

    for (column, computed, stays) in cases {
        let left = columns(&format!(
            "CREATE TABLE t (\"{column}\" int, late text GENERATED ALWAYS AS ({computed}) STORED);
             ALTER TABLE t DROP COLUMN \"{column}\" CASCADE;"
        ));

        assert_eq!(left.contains(&"late".to_owned()), stays, "{computed}");
    }
}

#[test]
fn a_column_with_a_name_postgresql_cuts_is_found_in_expressions() {
    let long = "c".repeat(70);

    assert!(
        columns(&format!(
            "CREATE TABLE t ({long} int, b int GENERATED ALWAYS AS ({long} + 1) STORED, d int);
             ALTER TABLE t DROP COLUMN {long} CASCADE;"
        )) == ["d"]
    );
}

#[test]
fn a_renamed_column_is_quoted_where_it_must_be() {
    let schema = folded(
        "CREATE TABLE t (a int, zip text, home text);
         CREATE INDEX one ON t ((a + 1));
         CREATE INDEX two ON t (((home).zip));
         ALTER TABLE t RENAME a TO \"order\";
         ALTER TABLE t RENAME zip TO code;",
    );
    let parts: Vec<_> = table(&schema, "t")
        .indexes
        .iter()
        .flat_map(|index| &index.parts)
        .collect();

    assert_eq!(
        parts,
        [
            &DatabaseIndexPart::Expression("\"order\" + 1".to_owned()),
            &DatabaseIndexPart::Expression("(home).zip".to_owned()),
        ]
    );
}

#[test]
fn a_comment_after_an_operator_is_one() {
    let schema = folded(
        "CREATE TABLE t (
             a text DEFAULT 'x' ||-- it's (one
                 'y', -- Shown
             b text DEFAULT 'x' ||/* a, 'b\n */ 'y',
             c text /* å */ -- Kept
         );",
    );
    let docs: Vec<_> = table(&schema, "t")
        .columns
        .iter()
        .map(|column| (column.name.as_str(), column.docs.as_deref()))
        .collect();
    let refused = refusal(&["CREATE TABLE t (id int);\n/* å\n */ -- '\nFROBNICATE /* ' */ t;"]);
    let statement = refused.statement.expect("a statement");

    assert_eq!(
        docs,
        [("a", Some("Shown")), ("b", None), ("c", Some("Kept"))]
    );
    assert_eq!(
        (statement.line, statement.text.as_str()),
        (4, "FROBNICATE /* ' */ t")
    );
}
