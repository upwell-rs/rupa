//! Which `--` comments document what.

use super::{folded, table};
use crate::{DatabaseSchema, DatabaseTypeKind, Engine, Folder, Plan};

/// The docs of the columns of table `name`, in order.
fn docs<'s>(schema: &'s DatabaseSchema, name: &str) -> Vec<Option<&'s str>> {
    table(schema, name)
        .columns
        .iter()
        .map(|column| column.docs.as_deref())
        .collect()
}

#[test]
fn lines_above_and_beside_a_column_are_its_docs() {
    let schema = folded(
        "CREATE TABLE notes (
             -- The key,
             --   made by the database
             id int, -- never reused
             title text -- shown first
             ,
             -- not for the next

             body text,
             /* a block */ rank int, /* another */ -- counts
             plain numeric(10, -- inside
                           2),
             last text -- the last
         );",
    );

    assert_eq!(
        docs(&schema, "notes"),
        [
            Some("The key,\n  made by the database\nnever reused"),
            Some("shown first"),
            None,
            Some("counts"),
            None,
            Some("the last"),
        ]
    );
}

#[test]
fn lines_directly_above_a_table_or_type_are_its_docs_and_a_header_is_not() {
    let schema = folded(
        "-- Creates everything
-- Version 1
CREATE TABLE first (id int);
-- Who writes
CREATE TABLE writers (id int);

-- Apart

CREATE TABLE apart (id int); -- not for the next
CREATE TABLE next (id int);
-- How one feels
CREATE TYPE mood AS ENUM ('a');
-- Where one lives
CREATE TYPE home AS (
    -- With a number
    street text,
    zip text -- short
);
-- An address
CREATE DOMAIN email AS text;",
    );
    let tables = ["first", "writers", "apart", "next"].map(|name| table(&schema, name));
    let types: Vec<_> = schema
        .types
        .iter()
        .map(|ty| (ty.name.as_str(), ty.docs.as_deref()))
        .collect();
    let home = schema
        .types
        .iter()
        .find_map(|ty| match &ty.kind {
            DatabaseTypeKind::Composite(fields) => Some(fields),
            _ => None,
        })
        .expect("the composite type");
    let fields: Vec<_> = home.iter().map(|field| field.docs.as_deref()).collect();

    assert_eq!(
        tables.map(|table| table.docs.as_deref()),
        [None, Some("Who writes"), None, None]
    );
    assert_eq!(
        types,
        [
            ("email", Some("An address")),
            ("home", Some("Where one lives")),
            ("mood", Some("How one feels")),
        ]
    );
    assert_eq!(fields, [Some("With a number"), Some("short")]);
}

#[test]
fn a_line_above_several_items_documents_none_of_them() {
    let schema = folded(
        "CREATE TABLE t (
             -- The first two
             a int, b int
             -- Led by a comma
             , c int
             -- Its own
             , d int, e int
         );

         -- Who may sign in
         CREATE TABLE users (id int, name text);
         -- Where one lives
         CREATE TYPE home AS (street text, zip text);
         -- The change
         ALTER TABLE users ADD COLUMN x int, ADD COLUMN y int;",
    );
    let home = &schema.types[0];

    assert_eq!(
        docs(&schema, "t"),
        [
            Some("The first two"),
            None,
            Some("Led by a comma"),
            Some("Its own"),
            None
        ]
    );
    assert_eq!(docs(&schema, "users"), [None; 4]);
    assert_eq!(
        table(&schema, "users").docs.as_deref(),
        Some("Who may sign in")
    );
    assert_eq!(home.docs.as_deref(), Some("Where one lives"));
    assert!(
        matches!(&home.kind, DatabaseTypeKind::Composite(fields)
            if fields.iter().all(|field| field.docs.is_none())),
        "{home:?}"
    );
}

#[test]
fn only_a_whole_file_starts_with_a_header() {
    let script = "-- Who writes\nCREATE TABLE writers (id int);";
    let mut folders = [(); 3].map(|()| Folder::new(Engine::Postgres));

    folders[0].script("1", 1, script).expect("a file folds");
    folders[1]
        .script("1", 4, script)
        .expect("a part of a file folds");
    folders[2]
        .plan("1", &Plan::new().sql(script))
        .expect("a step folds");

    let docs = folders.map(|folder| folder.finish().tables[0].docs.clone());

    assert_eq!(
        docs.each_ref().map(Option::as_deref),
        [None, Some("Who writes"), Some("Who writes")]
    );
}

#[test]
fn an_added_column_has_docs_too() {
    let schema = folded(
        "CREATE TABLE t (id int);

-- How many
ALTER TABLE t ADD COLUMN n int; -- at most ten
-- The change, not a column
ALTER TABLE t
    -- Its name
    ADD COLUMN name text,
    ADD COLUMN plain text;",
    );

    assert_eq!(
        docs(&schema, "t"),
        [None, Some("How many\nat most ten"), Some("Its name"), None]
    );
}

#[test]
fn docs_stay_with_a_renamed_column_and_dont_become_comments() {
    let schema = folded(
        "CREATE TABLE t (
             id int -- The key
         );
         ALTER TABLE t RENAME id TO key;",
    );

    assert_eq!(docs(&schema, "t"), [Some("The key")]);
    assert_eq!(table(&schema, "t").columns[0].comment, None);
}
