//! What renaming and dropping tables and columns do to keys, uniques,
//! indexes and other tables' foreign keys.

use super::*;
use crate::DatabaseIndexPart;

/// The column names of every index of `table`.
fn indexed(table: &DatabaseTable) -> Vec<(String, Vec<String>)> {
    table
        .indexes
        .iter()
        .map(|index| {
            let parts = index
                .parts
                .iter()
                .filter_map(|part| match part {
                    DatabaseIndexPart::Column(column) => Some(column.clone()),
                    _ => None,
                })
                .collect();

            (index.name.clone(), parts)
        })
        .collect()
}

#[test]
fn renaming_a_table_updates_the_keys_that_reference_it() {
    for engine in Engine::ALL {
        let schema = fold(
            engine,
            &[both(), Plan::new().rename_table(AUTHORS, "writers")],
        );
        let notes = table(&schema, "notes");

        assert_eq!(notes.foreign_keys[0].table, "writers", "{engine:?}");
    }

    let schema = fold(
        Engine::MySql,
        &[both(), Plan::new().rename_table(NOTES, "entries")],
    );

    assert_eq!(
        table(&schema, "entries").foreign_keys[0].name.as_deref(),
        Some("entries_ibfk_1"),
        "MySQL renames the keys it named after the table"
    );
}

#[test]
fn renaming_a_column_updates_keys_uniques_indexes_and_references() {
    let plans = [
        both(),
        Plan::new()
            .create_index(notes_index("notes_author", &["author_id", "title"]))
            .rename_column(AUTHORS, "id", "author")
            .rename_column(AUTHORS, "name", "full_name")
            .rename_column(NOTES, "author_id", "writer")
            .rename_column(NOTES, "title", "heading"),
    ];

    for engine in Engine::ALL {
        let schema = fold(engine, &plans);
        let authors = table(&schema, "authors");
        let notes = table(&schema, "notes");
        let key = &notes.foreign_keys[0];

        assert_eq!(authors.primary_key, ["author"], "{engine:?}");
        assert_eq!(authors.uniques[0].columns, ["full_name"], "{engine:?}");
        assert_eq!(
            (&key.columns[..], &key.references[..]),
            (&["writer".to_owned()][..], &["author".to_owned()][..]),
            "{engine:?}"
        );
        assert!(
            indexed(notes).contains(&(
                "notes_author".to_owned(),
                vec!["writer".to_owned(), "heading".to_owned()]
            )),
            "{engine:?}: {notes:?}"
        );
    }
}

#[test]
fn dropping_a_column_drops_its_keys_and_indexes_on_postgres() {
    let schema = fold(
        Engine::Postgres,
        &[
            both(),
            Plan::new()
                .create_index(notes_index("notes_pair", &["author_id", "title"]))
                .create_index(notes_index("notes_title", &["title"]))
                .drop_column(NOTES, "author_id")
                .drop_column(AUTHORS, "name")
                .drop_column(NOTES, "id"),
        ],
    );
    let notes = table(&schema, "notes");
    let authors = table(&schema, "authors");

    assert_eq!(notes.foreign_keys, []);
    assert_eq!(
        indexed(notes),
        [("notes_title".to_owned(), vec!["title".to_owned()])]
    );
    assert_eq!(authors.uniques, []);
    assert_eq!(notes.primary_key, Vec::<String>::new());
}

#[test]
fn dropping_a_column_takes_it_out_of_mysql_indexes() {
    let schema = fold(
        Engine::MySql,
        &[
            both(),
            Plan::new()
                .create_index(notes_index("notes_pair", &["title", "id"]))
                .create_index(notes_index("notes_title", &["title"]))
                .drop_column(NOTES, "title")
                .drop_column(AUTHORS, "name"),
        ],
    );

    assert_eq!(
        indexed(table(&schema, "notes")),
        [
            ("author_id".to_owned(), vec!["author_id".to_owned()]),
            ("notes_pair".to_owned(), vec!["id".to_owned()]),
        ]
    );
    assert_eq!(table(&schema, "authors").uniques, []);
}

#[test]
fn mysql_drops_a_foreign_keys_own_index_once_another_serves_it() {
    let schema = fold(
        Engine::MySql,
        &[
            both(),
            Plan::new().create_index(notes_index("notes_by_author", &["author_id", "title"])),
        ],
    );

    assert_eq!(
        indexed(table(&schema, "notes")),
        [(
            "notes_by_author".to_owned(),
            vec!["author_id".to_owned(), "title".to_owned()]
        )]
    );
}

#[test]
fn mysql_replaces_its_index_when_a_later_planned_foreign_key_serves_it() {
    let parents = Table::named("parents")
        .column(ColumnDef::new("id", ColumnType::BigInt))
        .column(ColumnDef::new("x", ColumnType::BigInt))
        .primary_key(["id", "x"]);
    let key = |columns: &[&'static str], referenced: &'static [&'static str]| {
        ForeignKey::new(
            columns.to_vec(),
            Reference {
                table: TableRef::new("parents"),
                columns: referenced,
            },
        )
    };

    for (later, expected) in [
        (key(&["a", "b"], &["id", "x"]), &["a", "b"][..]),
        (key(&["a"], &["id"]), &["a"]),
    ] {
        let mut children = Table::named("children")
            .column(ColumnDef::new("a", ColumnType::BigInt))
            .column(ColumnDef::new("b", ColumnType::BigInt))
            .foreign_key(key(&["a"], &["id"]));

        children.foreign_keys.push(later);

        let plan = Plan::new()
            .create_table(parents.clone())
            .create_table(children);
        let schema = fold(Engine::MySql, &[plan]);
        let children = table(&schema, "children");
        let expected: Vec<_> = expected.iter().map(|&column| column.to_owned()).collect();

        assert_eq!(children.foreign_keys.len(), 2, "{children:?}");
        assert_eq!(indexed(children), [("a".to_owned(), expected)]);
    }
}

#[test]
fn an_index_name_taken_by_another_table_is_refused_but_on_mysql() {
    let other = Index::new(
        "shared",
        AUTHORS,
        [IndexColumn::new("name", ColumnType::Text)],
    );
    let plans = [
        both(),
        Plan::new()
            .create_index(other)
            .create_index(notes_index("shared", &["title"])),
    ];

    for engine in [Engine::Postgres, Engine::Sqlite] {
        assert!(
            matches!(*refusal(engine, &plans).kind, FoldErrorKind::Exists { .. }),
            "{engine:?}"
        );
    }

    assert_eq!(
        table(&fold(Engine::MySql, &plans), "notes").indexes.len(),
        2
    );
}

#[test]
fn a_check_name_is_the_tables_own_on_postgres() {
    let twice = |table| Plan::new().add_constraint(table, check("checked"));
    let shared = fold(Engine::Postgres, &[both(), twice(AUTHORS), twice(NOTES)]);
    let repeated = refusal(Engine::Postgres, &[both(), twice(NOTES), twice(NOTES)]);

    assert_eq!(shared.tables.len(), 2);
    assert_eq!(
        repeated.to_string(),
        "3, step 1: constraint `checked` of table `notes` exists already, created by 2"
    );
}

#[test]
fn a_planned_table_references_itself_with_public_and_without() {
    let nodes = Table::named("nodes")
        .column(ColumnDef::new("id", ColumnType::BigInt))
        .primary_key(["id"])
        .foreign_key(ForeignKey::new(
            ["id"],
            Reference {
                table: TableRef::with_schema("public", "nodes"),
                columns: &["id"],
            },
        ));
    let schema = fold(Engine::Postgres, &[Plan::new().create_table(nodes)]);

    assert_eq!(table(&schema, "nodes").foreign_keys.len(), 1);
}

#[test]
fn a_foreign_key_shares_the_names_of_constraints_on_postgres() {
    let plans = [
        both(),
        Plan::new().add_constraint(NOTES, check("notes_author_id_fkey")),
    ];

    assert!(matches!(
        *refusal(Engine::Postgres, &plans).kind,
        FoldErrorKind::Exists { .. }
    ));
    assert_eq!(fold(Engine::Sqlite, &plans).tables.len(), 2);
}
