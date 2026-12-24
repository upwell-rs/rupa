//! Tests of what each kind of column is set to.

use serde::{Deserialize, Serialize};
use serde_json::json;

use super::*;
use crate::builder::{excluded, update};
use crate::capability::CanUpdateColumns;
use crate::column::{Codec, ColumnMeta, NullableJsonCodec};
use crate::entity::Relation;
use crate::expr::bind;
use crate::ir::{Statement, TableRef};
use crate::prepared::Bind;
use crate::scope::Within;
use crate::value::{Json, SqlType};

/// A document.
#[derive(Debug, Default, Serialize, Deserialize)]
struct Prefs {
    theme: String,
}

/// A relation with a column of each kind.
#[derive(Debug)]
struct Doc;

const DOCS: TableRef = TableRef::new("docs");

impl Doc {
    const WRAPPED: Column<Doc, Json<Prefs>, JsonKind> = Column::json_in(DOCS, "wrapped");
    const WRAPPED_NULLABLE: Column<Doc, Option<Json<Prefs>>, JsonKind> =
        Column::nullable_json_in(DOCS, "wrapped_nullable");
    const MARKED: Column<Doc, Prefs, JsonKind> = Column::json_in(DOCS, "marked");
    const MARKED_NULLABLE: Column<Doc, Option<Prefs>, JsonKind> =
        Column::nullable_json_in(DOCS, "marked_nullable");
    const RAW: Column<Doc, serde_json::Value, JsonKind> = Column::json_in(DOCS, "raw");
    const NOTE: Column<Doc, String, JsonKind> = Column::json_in(DOCS, "note");
    const NOTE_NULLABLE: Column<Doc, Option<String>, JsonKind> =
        Column::nullable_json_in(DOCS, "note_nullable");
    const SCORE: Column<Doc, i64, Scalar> = Column::scalar_in(DOCS, "score");
    const LIMIT: Column<Doc, Option<i64>, Scalar> = Column::scalar_in(DOCS, "limit");
}

impl Relation for Doc {
    const TABLE: TableRef = DOCS;
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

impl CanUpdateColumns for Doc {}

/// The node `column` is set to by `expr`.
fn set<T, K>(column: Column<Doc, T, K>, expr: impl SetExpr<T, K, Scope: Within<Doc>>) -> ExprNode {
    let update = update::<Doc>().set_expr(column, expr).affected();

    match update.into_statement() {
        Statement::Update(update) => update.set.into_iter().next().expect("one assignment").1,
        other => panic!("expected an update, got {other:?}"),
    }
}

fn column<T, K>(column: Column<Doc, T, K>) -> ExprNode {
    ExprNode::Column(column.column_ref())
}

#[test]
fn columns_and_expressions_fit_with_or_without_an_option() {
    assert_eq!(
        set(Doc::WRAPPED, Doc::WRAPPED_NULLABLE),
        column(Doc::WRAPPED_NULLABLE)
    );
    assert_eq!(
        set(Doc::WRAPPED_NULLABLE, Doc::WRAPPED),
        column(Doc::WRAPPED)
    );
    assert_eq!(
        set(Doc::MARKED, Doc::MARKED_NULLABLE),
        column(Doc::MARKED_NULLABLE)
    );
    assert_eq!(set(Doc::MARKED_NULLABLE, Doc::MARKED), column(Doc::MARKED));
    assert_eq!(set(Doc::SCORE, Doc::LIMIT), column(Doc::LIMIT));
    assert_eq!(
        set(Doc::MARKED, excluded(Doc::MARKED_NULLABLE)),
        ExprNode::Excluded("marked_nullable")
    );
    assert_eq!(
        set(Doc::MARKED_NULLABLE, excluded(Doc::MARKED)),
        ExprNode::Excluded("marked")
    );
}

#[test]
fn values_are_stored_as_the_field_stores_them() {
    let dark = || Prefs {
        theme: "dark".into(),
    };
    let (plain, wrapped) = (dark(), Json(dark()));
    let stored = ExprNode::Value(Value::Json(json!({ "theme": "dark" })));

    assert_eq!(set(Doc::WRAPPED, Json(dark())), stored);
    assert_eq!(set(Doc::WRAPPED, &wrapped), stored);
    assert_eq!(set(Doc::WRAPPED_NULLABLE, &wrapped), stored);
    assert_eq!(set(Doc::WRAPPED, bind(Json(dark()))), stored);
    assert_eq!(set(Doc::MARKED, dark()), stored);
    assert_eq!(set(Doc::MARKED, &plain), stored);
    assert_eq!(set(Doc::MARKED_NULLABLE, dark()), stored);
    assert_eq!(set(Doc::MARKED_NULLABLE, &plain), stored);
    assert_eq!(set(Doc::RAW, json!({ "theme": "dark" })), stored);
    assert_eq!(
        set(Doc::MARKED_NULLABLE, None),
        ExprNode::Value(Value::Null(SqlType::Json))
    );
}

#[test]
fn a_path_is_set_on_an_untyped_document() {
    let node = set(Doc::RAW, Doc::MARKED.path("theme").json());

    assert!(matches!(node, ExprNode::JsonPath { as_text: false, .. }));
}

#[test]
fn a_wrapped_value_takes_its_type_from_the_column() {
    let empty = ExprNode::Value(Value::Json(json!({ "theme": "" })));

    assert_eq!(set(Doc::WRAPPED, Json(Default::default())), empty);
    assert_eq!(set(Doc::WRAPPED_NULLABLE, Json(Default::default())), empty);
}

#[test]
fn a_marked_scalar_is_set_to_documents_only() {
    let ok = || "ok".to_owned();
    let borrowed = ok();
    let stored = ExprNode::Value(Value::Json(json!("ok")));

    assert_eq!(set(Doc::NOTE, ok()), stored);
    assert_eq!(set(Doc::NOTE, &borrowed), stored);
    assert_eq!(set(Doc::NOTE, bind(Json(ok()))), stored);
    assert_eq!(set(Doc::NOTE, bind(Some(Json(ok())))), stored);
    assert_eq!(set(Doc::NOTE_NULLABLE, ok()), stored);
    assert_eq!(set(Doc::NOTE_NULLABLE, bind(Json(ok()))), stored);
    assert_eq!(set(Doc::NOTE_NULLABLE, bind(Some(Json(ok())))), stored);
    assert_eq!(
        set(Doc::NOTE_NULLABLE, bind(None::<Json<String>>)),
        ExprNode::Value(Value::Null(SqlType::Json))
    );
}

#[test]
fn a_placeholder_binds_what_the_value_stores() {
    let argument = Json("ok".to_owned());
    let nodes = [
        set(Doc::NOTE, Placeholder::<Json<String>>::new(0)),
        set(Doc::NOTE, Placeholder::<&Json<String>>::new(0)),
        set(Doc::NOTE_NULLABLE, Placeholder::<Json<String>>::new(0)),
        set(
            Doc::NOTE_NULLABLE,
            Placeholder::<Option<Json<String>>>::new(0),
        ),
        set(Doc::WRAPPED, Placeholder::<Json<Prefs>>::new(0)),
        set(
            Doc::WRAPPED_NULLABLE,
            Placeholder::<&Option<Json<Prefs>>>::new(0),
        ),
        set(Doc::RAW, Placeholder::<serde_json::Value>::new(0)),
        set(Doc::RAW, Placeholder::<Option<serde_json::Value>>::new(0)),
    ];

    assert!(nodes.iter().all(|node| matches!(node, ExprNode::Param(_))));
    assert_eq!(
        ExprNode::Value(argument.bind().into_value()),
        set(Doc::NOTE, argument.0)
    );
    assert_eq!(
        Some(json!("ok")).bind().into_value(),
        Value::Json(json!("ok"))
    );
    assert_eq!(
        None::<serde_json::Value>.bind().into_value(),
        Value::Null(SqlType::Json)
    );
}

#[test]
fn a_wrapped_none_in_a_nullable_column_reads_back_as_none() {
    let node = set(Doc::NOTE_NULLABLE, bind(Json(None::<String>)));
    let decode = NullableJsonCodec::<String>::decode;
    let null = || Value::Json(serde_json::Value::Null);

    assert_eq!(node, ExprNode::Value(null()));
    assert_eq!(decode(null()).expect("JSON null decodes"), None);
    assert_eq!(
        Option::<Json<String>>::from_value(null()).expect("JSON null decodes"),
        None
    );
    assert_eq!(
        Option::<Json<serde_json::Value>>::from_value(null()).expect("JSON null decodes"),
        Some(Json(serde_json::Value::Null)),
        "a type that takes JSON null keeps it"
    );
    assert!(decode(Value::Json(json!(1))).is_err());
}

#[test]
fn a_proposed_wrapped_document_is_an_expression() {
    let excluded = excluded(Doc::WRAPPED);
    let expr: Expr<Json<Prefs>, Doc> = excluded.into();

    assert_eq!(expr.node(), &ExprNode::Excluded("wrapped"));
    assert_eq!(set(Doc::WRAPPED_NULLABLE, expr), excluded.into_counted());
}

#[test]
fn a_function_generic_over_scalars_passes_an_expression_on() {
    fn generic<T: ScalarColumn>(
        column: Column<Doc, T, Scalar>,
        expr: impl IntoExpr<T::Base, Scope: Within<Doc>>,
    ) -> ExprNode {
        set(column, expr)
    }

    assert_eq!(
        generic(Doc::LIMIT, 5),
        ExprNode::Value(Value::I64(5)),
        "a bound value"
    );
}
