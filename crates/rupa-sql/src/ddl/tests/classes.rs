use rupa_core::schema::{
    BtreeGist, ClassSupport, Constraint, Extension, Gist, JsonbPathOps, OpClass, OperatorClass,
    TrgmOps, Unique,
};

use super::*;

fn classed<const N: usize>(
    name: &'static str,
    kind: rupa_core::schema::IndexMethod,
    columns: [(&'static str, ColumnType, Option<OperatorClass>); N],
) -> Index {
    Index::new(
        name,
        NOTES,
        columns.map(|(name, ty, class)| IndexColumn {
            class,
            ..IndexColumn::new(name, ty)
        }),
    )
    .method(kind)
}

fn create(index: Index) -> SchemaOp {
    SchemaOp::CreateIndex(index)
}

const GIN_TRGM: OperatorClass = <TrgmOps as OpClass<Gin>>::CLASS;
const GIST_TRGM: OperatorClass = <TrgmOps as OpClass<Gist>>::CLASS;

/// A B-tree class every dialect lacks except PostgreSQL, from a made-up
/// extension.
const PATTERN: OperatorClass = OperatorClass::new("text_pattern_ops", BTree::METHOD)
    .extension(Extension::new("patterns"))
    .postgres(ClassSupport::Named("text_pattern_ops"))
    .mysql(ClassSupport::Unsupported("MySQL has no operator classes"))
    .sqlite(ClassSupport::Unsupported("SQLite has no operator classes"));

#[test]
fn named_classes_follow_their_column_as_quoted_identifiers() {
    let trigram = classed(
        "notes_title_trgm",
        Gin::METHOD,
        [("title", ColumnType::Text, Some(GIN_TRGM))],
    );
    let gist = classed(
        "notes_title_gist",
        Gist::METHOD,
        [("title", ColumnType::VarChar(80), Some(GIST_TRGM))],
    );
    let path = classed(
        "notes_doc_path",
        Gin::METHOD,
        [
            ("doc", ColumnType::Json, Some(JsonbPathOps::CLASS)),
            ("extra", ColumnType::Json, None),
        ],
    );

    assert_eq!(
        render_schema(&create(trigram), &Postgres).as_deref(),
        Ok(
            r#"CREATE INDEX "notes_title_trgm" ON "app"."notes" USING gin ("title" "gin_trgm_ops")"#
        )
    );
    assert_eq!(
        render_schema(&create(gist), &Postgres).as_deref(),
        Ok(
            r#"CREATE INDEX "notes_title_gist" ON "app"."notes" USING gist ("title" "gist_trgm_ops")"#
        )
    );
    assert_eq!(
        render_schema(&create(path), &Postgres).as_deref(),
        Ok(
            r#"CREATE INDEX "notes_doc_path" ON "app"."notes" USING gin ("doc" "jsonb_path_ops", "extra")"#
        )
    );
}

#[test]
fn a_default_class_writes_nothing() {
    let scalar = classed(
        "notes_author_title",
        Gist::METHOD,
        [
            ("author_id", ColumnType::BigInt, Some(BtreeGist::CLASS)),
            ("title", ColumnType::Text, Some(GIST_TRGM)),
        ],
    );

    assert_eq!(
        render_schema(&create(scalar), &Postgres).as_deref(),
        Ok(
            r#"CREATE INDEX "notes_author_title" ON "app"."notes" USING gist ("author_id", "title" "gist_trgm_ops")"#
        )
    );
}

#[test]
fn dialects_without_the_kind_refuse_it_before_the_class() {
    let trigram = classed(
        "notes_title_trgm",
        Gin::METHOD,
        [("title", ColumnType::Text, Some(GIN_TRGM))],
    );

    for (dialect, id, reason) in [
        (
            &MySql as &dyn Dialect,
            DialectId::MySql,
            "MySQL has no GIN indexes",
        ),
        (&Sqlite, DialectId::Sqlite, "SQLite has no GIN indexes"),
    ] {
        assert_eq!(
            render_schema(&create(trigram.clone()), dialect),
            Err(refusal(
                "notes_title_trgm",
                id,
                IndexRefusal::Kind {
                    kind: "gin",
                    reason
                }
            ))
        );
    }
}

#[test]
fn a_class_the_dialect_lacks_is_refused_naming_its_extension() {
    let pattern = classed(
        "notes_title_pattern",
        BTree::METHOD,
        [("title", ColumnType::VarChar(80), Some(PATTERN))],
    );
    let error =
        render_schema(&create(pattern.clone()), &Sqlite).expect_err("SQLite has no classes");

    assert_eq!(
        render_schema(&create(pattern.clone()), &Postgres).as_deref(),
        Ok(r#"CREATE INDEX "notes_title_pattern" ON "app"."notes" ("title" "text_pattern_ops")"#)
    );
    assert_eq!(
        error,
        refusal(
            "notes_title_pattern",
            DialectId::Sqlite,
            IndexRefusal::Class {
                class: "text_pattern_ops",
                reason: "SQLite has no operator classes",
                extension: Some("patterns"),
            }
        )
    );
    assert!(
        error.to_string().contains("extension `patterns`"),
        "{error}"
    );
    assert!(matches!(
        render_schema(&create(pattern), &MySql),
        Err(RenderError::Schema(ref schema)) if matches!(
            **schema,
            SchemaError::Index { reason: IndexRefusal::Class { class: "text_pattern_ops", .. }, .. }
        )
    ));
}

#[test]
fn a_class_of_another_kind_is_refused() {
    let mismatched = classed(
        "notes_title_trgm",
        Gist::METHOD,
        [("title", ColumnType::Text, Some(GIN_TRGM))],
    );

    assert_eq!(
        render_schema(&create(mismatched), &Postgres),
        Err(refusal(
            "notes_title_trgm",
            DialectId::Postgres,
            IndexRefusal::ClassKind {
                class: "gin_trgm_ops",
                class_kind: "gin",
                kind: "gist",
            }
        ))
    );
}

#[test]
fn extensions_are_created_and_dropped_on_postgres_only() {
    let create = SchemaOp::CreateExtension(Extension::PG_TRGM);
    let drop = SchemaOp::DropExtension(Extension::BTREE_GIST);

    assert_eq!(
        render_schema(&create, &Postgres).as_deref(),
        Ok(r#"CREATE EXTENSION IF NOT EXISTS "pg_trgm""#)
    );
    assert_eq!(
        render_schema(&drop, &Postgres).as_deref(),
        Ok(r#"DROP EXTENSION IF EXISTS "btree_gist""#)
    );

    for (dialect, id) in [
        (&MySql as &dyn Dialect, DialectId::MySql),
        (&Sqlite, DialectId::Sqlite),
    ] {
        assert_eq!(
            render_schema(&create, dialect),
            Err(RenderError::Schema(Box::new(SchemaError::Extension {
                extension: "pg_trgm",
                dialect: id,
            })))
        );
    }
}

#[test]
fn a_unique_constraint_cannot_name_a_class() {
    let unique = Unique::new(
        "notes_title_unique",
        [IndexColumn::new("title", ColumnType::VarChar(80)).class(PATTERN)],
    );
    let expected = Err(RenderError::Schema(Box::new(
        SchemaError::ConstraintClass {
            constraint: "notes_title_unique",
            column: "title",
        },
    )));

    assert_eq!(
        render_schema(
            &SchemaOp::AddConstraint {
                table: NOTES,
                constraint: Constraint::Unique(unique.clone()),
            },
            &Postgres,
        ),
        expected
    );
    assert_eq!(
        render_schema(
            &SchemaOp::CreateTable(notes().constraint(unique)),
            &Postgres
        ),
        expected
    );
}
