use super::*;
use crate::column::{Column, ColumnMeta, Scalar};
use crate::expr::{Expr, ExprOps, IntoExpr};
use crate::ir::{ColumnRef, ExprNode, TableRef};
use crate::schema::{DdlExpr, IndexExpr};

fn lower_title() -> Expr<String> {
    Expr::call("lower", [Expr::<String>::from_node(Doc::TITLE.into_node())])
}

fn json_expr() -> Expr<serde_json::Value> {
    Expr::from_node(ExprNode::Column(ColumnRef::new("meta")))
}

#[test]
fn expressions_become_index_parts_scoped_to_the_entity() {
    let index = BTree::on_expr::<Doc>("docs_title_lower", lower_title())
        .unique()
        .build();
    let [IndexPart::Expr(part)] = index.parts.as_slice() else {
        panic!("one expression part, got {:?}", index.parts);
    };

    assert_eq!(index.table, Doc::TABLE);
    assert!(index.unique);
    assert_eq!(part.ty, ColumnType::Text);
    assert_eq!(part.expr, DdlExpr::of::<Doc, String>(lower_title()));
    assert_eq!(part.expr.scope, Some(Doc::COLUMNS));
    assert_eq!(index.columns().count(), 0);
}

#[test]
fn columns_and_expressions_keep_their_order() {
    let index = BTree::on("docs_owner_title", Doc::OWNER)
        .and_expr(lower_title())
        .and(Doc::SLUG)
        .build();
    let shape: Vec<_> = index
        .parts
        .iter()
        .map(|part| matches!(part, IndexPart::Expr(_)))
        .collect();

    assert_eq!(shape, [false, true, false]);
    assert_eq!(index.columns().count(), 2);
}

#[test]
fn json_results_follow_the_json_kinds() {
    let gin = Gin::on_expr::<Doc>("docs_meta_expr", json_expr()).build();
    let btree = Index::on_expr::<Doc>("docs_meta_btree", json_expr());
    let nullable = Gin::on_expr::<Doc>(
        "docs_meta_nullable",
        Expr::<Option<serde_json::Value>>::from_node(ExprNode::Column(ColumnRef::new("meta"))),
    )
    .build();

    for index in [&gin, &btree, &nullable] {
        let [IndexPart::Expr(IndexExpr { ty, .. })] = index.parts.as_slice() else {
            panic!("one expression part, got {:?}", index.parts);
        };

        assert_eq!(*ty, ColumnType::Json);
    }
}

#[test]
fn a_filter_sets_the_predicate_scoped_to_the_entity() {
    let condition = Doc::OWNER.is_null();
    let index: Index = BTree::on("docs_unowned", Doc::SLUG)
        .filter(condition.clone())
        .into();

    assert_eq!(
        index.predicates,
        [DdlExpr::of::<Doc, bool>(condition.clone())]
    );
    assert_eq!(index.predicates[0].scope, Some(Doc::COLUMNS));
    assert!(Index::on("plain", Doc::SLUG).predicates.is_empty());
    assert_eq!(
        Index::on("literal", Doc::SLUG)
            .filter(DdlExpr::new(condition.into_node()))
            .predicates[0]
            .scope,
        None
    );
}

#[test]
fn repeated_filters_keep_their_order_and_their_own_scope() {
    let closed = Doc::OWNER.is_null();
    let titled = Doc::TITLE.eq("a");
    let index: Index = BTree::on("docs_unowned", Doc::SLUG)
        .filter(closed.clone())
        .filter(titled.clone())
        .into();
    let mixed = Index::on("literal", Doc::SLUG)
        .filter(DdlExpr::new(closed.clone().into_node()))
        .filter(DdlExpr::of::<Doc, bool>(titled.clone()));

    assert_eq!(
        index.predicates,
        [
            DdlExpr::of::<Doc, bool>(closed),
            DdlExpr::of::<Doc, bool>(titled)
        ]
    );
    assert_eq!(
        mixed
            .predicates
            .iter()
            .map(|predicate| predicate.scope)
            .collect::<Vec<_>>(),
        [None, Some(Doc::COLUMNS)]
    );
}

struct Other;

impl Relation for Other {
    const TABLE: TableRef = TableRef::new("others");
    const ID_COLUMNS: &'static [&'static str] = &["title"];
    const COLUMNS: &'static [ColumnMeta] = &[];
}

impl Other {
    const TITLE: Column<Other, String, Scalar> =
        Column::scalar_in(TableRef::new("others"), "title");
}

fn table_of(expr: &DdlExpr) -> Option<TableRef> {
    match &expr.node {
        ExprNode::Column(column) => column.table,
        ExprNode::Binary(_, lhs, _) => match &**lhs {
            ExprNode::Column(column) => column.table,
            other => panic!("not a column: {other:?}"),
        },
        other => panic!("not a column comparison: {other:?}"),
    }
}

#[test]
fn handles_record_their_entitys_table_in_conditions_and_expressions() {
    let filtered: Index = BTree::on("docs_slug", Doc::SLUG)
        .filter(Doc::TITLE.eq("a"))
        .into();
    let foreign: Index = BTree::on("docs_slug", Doc::SLUG)
        .filter(Other::TITLE.eq("a").unscoped())
        .into();
    let expression = BTree::on_expr::<Doc>(
        "docs_other_title",
        Expr::<String>::from_node(Other::TITLE.into_node()),
    )
    .build();
    let [IndexPart::Expr(part)] = expression.parts.as_slice() else {
        panic!("one expression part");
    };

    assert_eq!(table_of(&filtered.predicates[0]), Some(Doc::TABLE));
    assert_eq!(
        table_of(&foreign.predicates[0]),
        Some(TableRef::new("others"))
    );
    assert_eq!(table_of(&part.expr), Some(TableRef::new("others")));
    assert_ne!(filtered.predicates, foreign.predicates);
}

#[test]
fn a_handle_without_a_table_leaves_its_node_untabled() {
    let bare: Column<Doc, String, Scalar> = Column::scalar("title");

    assert_eq!(bare.table(), None);
    assert_eq!(bare.column_ref(), ColumnRef::new("title"));
    assert_eq!(
        Doc::TITLE.column_ref(),
        ColumnRef::new("title").in_table(Doc::TABLE)
    );
    assert_eq!(
        Doc::TITLE.in_table(TableRef::new("x")).table(),
        Some(TableRef::new("x"))
    );
}
