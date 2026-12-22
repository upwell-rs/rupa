//! Each step on tables, as each engine reports what it leaves behind.

use std::error::Error as _;

use rupa_core::SqlType;
use rupa_core::custom::{CompositeField, CustomType, TypeName};
use rupa_core::schema::{ColumnDef, ColumnType, ConstraintKind, Unique};

use super::*;
use crate::{DatabaseIndexPart, DatabaseUnique, Supplied};

#[test]
fn a_created_table_reads_as_each_engine_reports_it() {
    let cases = [
        (
            Engine::Postgres,
            ["bigint", "character varying(64)"],
            Some("authors_name_key"),
            Some("notes_author_id_fkey"),
            0,
        ),
        (
            Engine::MySql,
            ["bigint", "varchar(64)"],
            Some("name"),
            Some("notes_ibfk_1"),
            1,
        ),
        (Engine::Sqlite, ["INTEGER", "TEXT"], None, None, 0),
    ];

    for (engine, declared, unique, key, indexes) in cases {
        let schema = fold(engine, &[both()]);
        let authors = table(&schema, "authors");
        let notes = table(&schema, "notes");
        let spelled: Vec<_> = authors
            .columns
            .iter()
            .map(|c| c.declared.as_str())
            .collect();

        assert_eq!(spelled, declared, "{engine:?}");
        assert_eq!(
            authors.columns[0].supplied,
            Some(Supplied::Identity),
            "{engine:?}"
        );
        assert!(!authors.columns[0].nullable, "{engine:?}: a key column");
        assert_eq!(authors.primary_key, ["id"], "{engine:?}");
        assert_eq!(
            authors.uniques,
            [DatabaseUnique {
                name: unique.map(str::to_owned),
                ..DatabaseUnique::new(vec!["name".to_owned()])
            }],
            "{engine:?}"
        );
        assert_eq!(notes.foreign_keys.len(), 1, "{engine:?}");
        assert_eq!(notes.foreign_keys[0].name.as_deref(), key, "{engine:?}");
        assert_eq!(notes.foreign_keys[0].table, "authors", "{engine:?}");
        assert_eq!(
            notes.indexes.len(),
            indexes,
            "{engine:?}: MySQL indexes a foreign key"
        );
        assert!(notes.columns[2].nullable, "{engine:?}");
    }
}

#[test]
fn tables_drop_and_rename() {
    let schema = fold(
        Engine::Postgres,
        &[
            both(),
            Plan::new()
                .rename_table(NOTES, "entries")
                .drop_table(AUTHORS),
        ],
    );
    let names: Vec<_> = schema.tables.iter().map(|t| t.name.as_str()).collect();

    assert_eq!(names, ["entries"]);
}

#[test]
fn columns_add_drop_and_rename() {
    let schema = fold(
        Engine::Postgres,
        &[
            both(),
            Plan::new()
                .add_column_to(NOTES, ColumnDef::new("body", ColumnType::Text).nullable())
                .rename_column(NOTES, "title", "heading")
                .drop_column(NOTES, "body"),
        ],
    );

    assert_eq!(columns(&schema, "notes"), ["id", "heading", "author_id"]);
}

#[test]
fn indexes_are_created_and_dropped() {
    let schema = fold(
        Engine::Postgres,
        &[
            both(),
            Plan::new()
                .create_index(notes_index("notes_author", &["author_id"]).unique())
                .create_index(notes_index("notes_title", &["title"]))
                .drop_index(NOTES, "notes_title"),
        ],
    );
    let [index] = table(&schema, "notes").indexes.as_slice() else {
        panic!("one index is left: {schema:?}");
    };

    assert_eq!(index.name, "notes_author");
    assert!(index.unique);
    assert_eq!(
        index.parts,
        [DatabaseIndexPart::Column("author_id".to_owned())]
    );
}

#[test]
fn constraints_are_added_and_dropped() {
    let unique = Unique::new("notes_title", [IndexColumn::new("title", ColumnType::Text)]);
    let schema = fold(
        Engine::Postgres,
        &[
            both(),
            Plan::new()
                .add_constraint(NOTES, unique)
                .add_constraint(NOTES, check("notes_checked"))
                .drop_constraint(NOTES, "notes_checked", ConstraintKind::Check),
        ],
    );
    let names: Vec<_> = table(&schema, "notes")
        .uniques
        .iter()
        .map(|u| u.name.as_deref())
        .collect();

    assert_eq!(names, [Some("notes_title")]);
    assert_eq!(
        refusal(
            Engine::Postgres,
            &[
                both(),
                Plan::new().drop_constraint(NOTES, "notes_checked", ConstraintKind::Check)
            ],
        )
        .kind
        .to_string(),
        "no earlier migration creates constraint `notes_checked` of table `notes`"
    );
}

#[test]
fn comments_are_kept_where_the_engine_keeps_them() {
    let plans = [
        both(),
        Plan::new()
            .comment_table(NOTES, Some("Notes"))
            .comment_column(
                NOTES,
                ColumnDef::new("title", ColumnType::Text).comment("Title"),
            ),
    ];

    for engine in Engine::ALL {
        let schema = fold(engine, &plans);
        let notes = table(&schema, "notes");
        let kept = engine != Engine::Sqlite;

        assert_eq!(notes.comment.is_some(), kept, "{engine:?}");
        assert_eq!(notes.columns[1].comment.is_some(), kept, "{engine:?}");
    }
}

#[test]
fn sql_rupa_cant_read_or_an_unknown_name_is_refused() {
    let sql = refusal(Engine::Postgres, &[Plan::new().sql(OPAQUE)]);
    let unknown = refusal(Engine::Postgres, &[Plan::new().drop_table(NOTES)]);

    assert!(matches!(*sql.kind, FoldErrorKind::Unreadable), "{sql:?}");
    assert_eq!((sql.migration.as_str(), sql.step), ("1", Some(1)));
    assert!(
        matches!(&*unknown.kind, FoldErrorKind::Unknown { object } if *object == table_object("notes")),
        "{unknown:?}"
    );
}

#[test]
fn what_an_earlier_plan_dropped_renamed_or_made_is_refused_naming_it() {
    let renamed = refusal(
        Engine::Postgres,
        &[
            both(),
            Plan::new().rename_column(NOTES, "title", "heading"),
            Plan::new().drop_column(NOTES, "title"),
        ],
    );
    let dropped = refusal(
        Engine::Postgres,
        &[
            both(),
            Plan::new().drop_table(NOTES),
            Plan::new().drop_table(NOTES),
        ],
    );
    let made = refusal(
        Engine::Postgres,
        &[both(), Plan::new().create_table(notes())],
    );

    assert_eq!(
        renamed.to_string(),
        "3, step 1: column `title` of table `notes` was renamed to `heading` by 2"
    );
    assert_eq!(
        dropped.to_string(),
        "3, step 1: table `notes` was dropped by 2"
    );
    assert_eq!(
        made.to_string(),
        "2, step 1: table `notes` exists already, created by 1"
    );
}

#[test]
fn mysql_and_sqlite_compare_column_names_without_case() {
    for engine in [Engine::MySql, Engine::Sqlite] {
        let schema = fold(engine, &[both(), Plan::new().drop_column(NOTES, "TITLE")]);

        assert_eq!(columns(&schema, "notes"), ["id", "author_id"], "{engine:?}");
    }

    assert!(matches!(
        refusal(
            Engine::Postgres,
            &[both(), Plan::new().drop_column(NOTES, "TITLE")]
        )
        .kind
        .as_ref(),
        FoldErrorKind::Unknown { .. }
    ));
}

#[test]
fn a_step_the_engine_cant_write_keeps_the_reason_as_its_source() {
    static POINT: CustomType = CustomType::composite(
        TypeName::new(None, "point", r#""point""#),
        &[CompositeField::new("x", SqlType::I32, ColumnType::Int)],
    );

    let refused = refusal(
        Engine::MySql,
        &[Plan::new().create_table(
            Table::named("places").column(ColumnDef::new("at", ColumnType::Custom(&POINT))),
        )],
    );
    let source = refused.source().expect("the renderer's error").to_string();

    assert_eq!(
        refused.to_string(),
        "1, step 1: the engine can't write the step"
    );
    assert!(!refused.to_string().contains(&source), "{source}");
}

#[test]
fn a_foreign_key_without_columns_folds() {
    let empty = ForeignKey::new(
        [],
        Reference {
            table: AUTHORS,
            columns: &[],
        },
    );

    for engine in Engine::ALL {
        let plans = [
            both(),
            Plan::new().create_table(Table::named("empty").foreign_key(empty.clone())),
        ];

        assert_eq!(
            table(&fold(engine, &plans), "empty").indexes,
            [],
            "{engine:?}"
        );
    }
}

#[test]
fn a_name_with_a_schema_is_another_than_one_without() {
    let drop = |schema| Plan::new().drop_table(TableRef::with_schema(schema, "notes"));

    for (engine, schema) in [(Engine::Postgres, "app"), (Engine::MySql, "public")] {
        assert_eq!(
            refusal(engine, &[both(), drop(schema)]).to_string(),
            format!("2, step 1: no earlier migration creates table `{schema}.notes`")
        );
    }
}

#[test]
fn postgresql_names_in_public_are_those_without_a_schema() {
    let public = TableRef::with_schema("public", "notes");
    let schema = fold(Engine::Postgres, &[both(), Plan::new().drop_table(public)]);

    assert_eq!(schema.tables.len(), 1, "{schema:?}");
}
