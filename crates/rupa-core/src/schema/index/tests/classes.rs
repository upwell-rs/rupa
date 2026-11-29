use super::*;
use crate::column::{Dynamic, Json};
use crate::value::Json as JsonValue;

struct Typed;

impl Typed {
    const ID: Column<Typed, i64, Scalar> = Column::scalar_in(<Typed as Relation>::TABLE, "id");
    const DOC: Column<Typed, JsonValue<Vec<String>>, Scalar> =
        Column::scalar_in(<Typed as Relation>::TABLE, "doc");
    const PREVIOUS: Column<Typed, Option<JsonValue<Vec<String>>>, Scalar> =
        Column::scalar_in(<Typed as Relation>::TABLE, "previous");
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
    let gin = Gin::on_with("docs_title", TrgmOps, Doc::TITLE).build();
    let gist = Gist::on_with("docs_slug", TrgmOps, Doc::SLUG).build();

    assert_eq!(gin.kind, Gin::METHOD);
    assert_eq!(
        gin.columns().copied().collect::<Vec<_>>(),
        [classed(
            "title",
            ColumnType::Text,
            <TrgmOps as OpClass<Gin>>::CLASS
        )]
    );
    assert_eq!(gist.kind, Gist::METHOD);
    assert_eq!(
        gist.columns().copied().collect::<Vec<_>>(),
        [classed(
            "slug",
            ColumnType::VarChar(64),
            <TrgmOps as OpClass<Gist>>::CLASS
        )]
    );
}

#[test]
fn classed_and_default_columns_mix_in_one_index() {
    let gist = Gist::on_with("docs_owner_title", BtreeGist, Doc::OWNER)
        .and_with(TrgmOps, Doc::TITLE)
        .build();
    let gin = Gin::on("docs_meta", Doc::META)
        .and_with(JsonbPathOps, Doc::TAGS)
        .build();

    assert_eq!(
        gist.columns().copied().collect::<Vec<_>>(),
        [
            classed("owner", ColumnType::BigInt, BtreeGist::CLASS),
            classed("title", ColumnType::Text, <TrgmOps as OpClass<Gist>>::CLASS),
        ]
    );
    assert_eq!(
        gin.columns().map(|c| c.class).collect::<Vec<_>>(),
        [None, Some(JsonbPathOps::CLASS)]
    );
}

#[test]
fn typed_json_values_take_gin_and_jsonb_path_ops() {
    let gin = Gin::on("typed_doc", Typed::DOC)
        .and(Typed::PREVIOUS)
        .build();
    let path = Gin::on_with("typed_doc_path", JsonbPathOps, Typed::DOC)
        .and_with(JsonbPathOps, Typed::PREVIOUS)
        .build();

    assert_eq!(
        gin.columns().map(|c| (c.name, c.ty)).collect::<Vec<_>>(),
        [("doc", ColumnType::Json), ("previous", ColumnType::Json)]
    );
    assert!(path.columns().all(|c| c.class == Some(JsonbPathOps::CLASS)));
    assert_eq!(BTree::on("typed_id", Typed::ID).build().kind, BTree::METHOD);
}

#[test]
fn dynamic_handles_take_classes_too() {
    let table = TableRef::new("ledger");
    let memo = Column::<Dynamic, (), Scalar>::dynamic::<String>(table, "memo");
    let doc = Column::<Dynamic, (), Json>::dynamic_json::<serde_json::Value>(table, "doc");
    let index = Gin::on_dynamic_with("ledger_memo", TrgmOps, memo)
        .and_with(JsonbPathOps, doc)
        .build();

    assert_eq!(index.table, table);
    assert_eq!(
        index.columns().map(|c| c.class).collect::<Vec<_>>(),
        [
            Some(<TrgmOps as OpClass<Gin>>::CLASS),
            Some(JsonbPathOps::CLASS)
        ]
    );
}

#[test]
fn built_in_classes_declare_their_kind_extension_and_dialects() {
    let trgm = <TrgmOps as OpClass<Gin>>::CLASS;

    assert_eq!((trgm.name, trgm.kind), ("gin_trgm_ops", "gin"));
    assert_eq!(trgm.extension, Some(Extension::PG_TRGM));
    assert_eq!(
        trgm.support(DialectId::Postgres),
        ClassSupport::Named("gin_trgm_ops")
    );
    assert!(matches!(
        trgm.support(DialectId::MySql),
        ClassSupport::Unsupported(_)
    ));
    assert_eq!(<TrgmOps as OpClass<Gist>>::CLASS.kind, "gist");
    assert_eq!(JsonbPathOps::CLASS.extension, None);
    assert_eq!(BtreeGist::CLASS.extension, Some(Extension::BTREE_GIST));
    assert_eq!(
        BtreeGist::CLASS.support(DialectId::Postgres),
        ClassSupport::Default
    );
    assert!(matches!(
        BtreeGist::CLASS.support(DialectId::Memory),
        ClassSupport::Unsupported(_)
    ));
}
