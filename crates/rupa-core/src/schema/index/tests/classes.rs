//! Tests of operator classes on index columns.

use super::*;
use crate::Json;
use crate::column::{Dynamic, JsonColumn, JsonKind};
use crate::varchar::VarChar;

/// A text class of both GIN and GiST, provided by an extension, as
/// PostgreSQL's trigram classes are.
struct Words;

/// A GIN class over JSON documents of any type.
struct Paths;

/// A GiST class the dialect installs as the types' default.
struct Scalars;

const NONE: ClassSupport = ClassSupport::Unsupported("no classes");

impl OpClass<Gin> for Words {
    const CLASS: OperatorClass = OperatorClass::new("gin_words", Gin::METHOD)
        .extension("words")
        .postgres(ClassSupport::Named("gin_words"))
        .mysql(NONE)
        .sqlite(NONE);
}

impl OpClass<Gist> for Words {
    const CLASS: OperatorClass = OperatorClass::new("gist_words", Gist::METHOD)
        .extension("words")
        .postgres(ClassSupport::Named("gist_words"))
        .mysql(NONE)
        .sqlite(NONE);
}

impl OpClass<Gin> for Paths {
    const CLASS: OperatorClass =
        OperatorClass::new("paths", Gin::METHOD).postgres(ClassSupport::Named("paths"));
}

impl OpClass<Gist> for Scalars {
    const CLASS: OperatorClass =
        OperatorClass::new("scalars", Gist::METHOD).postgres(ClassSupport::Default);
}

impl JsonOpClass for Paths {}

impl IndexableWith<Words> for String {}

impl IndexableWith<Words> for VarChar<64> {}

impl IndexableWith<Scalars> for Option<i64> {}

impl<T: JsonColumn> IndexableWith<Paths> for Json<T> {}

impl<T: JsonColumn> IndexableWith<Paths> for Option<Json<T>> {}

/// A table with an id and [`Json`] columns, one of them nullable.
struct Typed;

impl Typed {
    const ID: Column<Typed, i64, Scalar> = Column::scalar_in(<Typed as Relation>::TABLE, "id");
    const DOC: Column<Typed, Json<Vec<String>>, JsonKind> =
        Column::json_in(<Typed as Relation>::TABLE, "doc");
    const PREVIOUS: Column<Typed, Option<Json<Vec<String>>>, JsonKind> =
        Column::nullable_json_in(<Typed as Relation>::TABLE, "previous");
}

impl Relation for Typed {
    const TABLE: TableRef = TableRef::new("typed");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [crate::column::ColumnMeta] = &[];
}

fn classed(name: &'static str, ty: ColumnType, class: OperatorClass) -> IndexColumn {
    IndexColumn::new(name, ty).in_table(Doc::TABLE).class(class)
}

#[test]
fn a_class_is_recorded_on_the_column_it_compares() {
    let gin = Gin::on_with("docs_title", Words, Doc::TITLE).build();
    let gist = Gist::on_with("docs_slug", Words, Doc::SLUG).build();

    assert_eq!(gin.kind, Gin::METHOD);
    assert_eq!(
        gin.columns().copied().collect::<Vec<_>>(),
        [classed(
            "title",
            ColumnType::Text,
            <Words as OpClass<Gin>>::CLASS
        )]
    );
    assert_eq!(gist.kind, Gist::METHOD);
    assert_eq!(
        gist.columns().copied().collect::<Vec<_>>(),
        [classed(
            "slug",
            ColumnType::VarChar(64),
            <Words as OpClass<Gist>>::CLASS
        )]
    );
}

#[test]
fn classed_and_default_columns_mix_in_one_index() {
    let gist = Gist::on_with("docs_owner_title", Scalars, Doc::OWNER)
        .and_with(Words, Doc::TITLE)
        .build();
    let gin = Gin::on("docs_meta", Doc::META)
        .and_with(Paths, Doc::TAGS)
        .build();

    assert_eq!(
        gist.columns().copied().collect::<Vec<_>>(),
        [
            classed("owner", ColumnType::BigInt, Scalars::CLASS),
            classed("title", ColumnType::Text, <Words as OpClass<Gist>>::CLASS),
        ]
    );
    assert_eq!(
        gin.columns().map(|c| c.class).collect::<Vec<_>>(),
        [None, Some(Paths::CLASS)]
    );
}

#[test]
fn typed_json_values_take_gin_and_json_classes() {
    let gin = Gin::on("typed_doc", Typed::DOC)
        .and(Typed::PREVIOUS)
        .build();
    let path = Gin::on_with("typed_doc_path", Paths, Typed::DOC)
        .and_with(Paths, Typed::PREVIOUS)
        .build();

    assert_eq!(
        gin.columns().map(|c| (c.name, c.ty)).collect::<Vec<_>>(),
        [("doc", ColumnType::Json), ("previous", ColumnType::Json)]
    );
    assert!(path.columns().all(|c| c.class == Some(Paths::CLASS)));
    assert_eq!(BTree::on("typed_id", Typed::ID).build().kind, BTree::METHOD);
}

#[test]
fn dynamic_handles_take_classes_too() {
    let table = TableRef::new("ledger");
    let memo = Column::<Dynamic, (), Scalar>::dynamic::<String>(table, "memo");
    let doc = Column::<Dynamic, (), JsonKind>::dynamic_json::<serde_json::Value>(table, "doc");
    let index = Gin::on_dynamic_with("ledger_memo", Words, memo)
        .and_with(Paths, doc)
        .build();

    assert_eq!(index.table, table);
    assert_eq!(
        index.columns().map(|c| c.class).collect::<Vec<_>>(),
        [Some(<Words as OpClass<Gin>>::CLASS), Some(Paths::CLASS)]
    );
}

#[test]
fn a_class_declares_its_kind_extension_and_dialects() {
    let words = <Words as OpClass<Gin>>::CLASS;

    assert_eq!((words.name, words.kind), ("gin_words", "gin"));
    assert_eq!(words.extension, Some("words"));
    assert_eq!(
        words.support(DialectId::Postgres),
        ClassSupport::Named("gin_words")
    );
    assert!(matches!(
        words.support(DialectId::MySql),
        ClassSupport::Unsupported(_)
    ));
    assert_eq!(Paths::CLASS.extension, None);
    assert!(matches!(
        Paths::CLASS.support(DialectId::Sqlite),
        ClassSupport::Unsupported(_)
    ));
    assert!(matches!(
        Scalars::CLASS.support(DialectId::Memory),
        ClassSupport::Unsupported(_)
    ));
}
