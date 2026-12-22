//! What an index's key and condition name, for folding a rename or a drop.

use rupa_core::ir::{BinOp, ColumnRef, ExprNode, UnOp};
use rupa_core::schema::{DdlExpr, IndexExpr};

use super::*;

fn column(name: &'static str) -> Box<ExprNode> {
    Box::new(ExprNode::Column(ColumnRef::new(name)))
}

/// An index over a column, that column as an expression and a comparison,
/// with a condition on a third column.
fn index() -> Index {
    let mut index = Index::new(
        "notes_key",
        NOTES,
        [IndexColumn::new("title", ColumnType::VarChar(200))],
    );
    let expressions = [
        (*column("id"), ColumnType::BigInt),
        (
            ExprNode::Binary(BinOp::Gt, column("id"), column("title")),
            ColumnType::Bool,
        ),
    ];

    for (node, ty) in expressions {
        index.parts.push(
            IndexExpr {
                expr: DdlExpr::new(node),
                ty,
            }
            .into(),
        );
    }

    index.filter(DdlExpr::new(ExprNode::Unary(
        UnOp::IsNotNull,
        column("body"),
    )))
}

#[test]
fn a_key_and_its_condition_follow_renames_under_the_names_they_were_written_with() {
    use IndexKeyPartKind::{Column, Expression};

    let swapped = [("id", "title"), ("title", "id"), ("body", "the \"text\"")]
        .map(|(name, now)| (name, now.to_owned()));
    let written = index_key_text(&index(), &[], &Postgres).expect("a key");
    let renamed = index_key_text(&index(), &swapped, &Postgres).expect("a renamed key");
    let texts = |key: &IndexKeyText| {
        key.parts
            .iter()
            .map(|part| (part.text.clone(), part.kind))
            .collect::<Vec<_>>()
    };
    let parts =
        |parts: [(&str, IndexKeyPartKind); 3]| parts.map(|(text, kind)| (text.to_owned(), kind));

    assert_eq!(
        texts(&written),
        parts([
            ("title", Column),
            ("id", Column),
            (r#""id" > "title""#, Expression)
        ])
    );
    assert_eq!(written.predicate.as_deref(), Some(r#""body" IS NOT NULL"#));
    assert_eq!(
        texts(&renamed),
        parts([
            ("id", Column),
            ("title", Column),
            (r#""title" > "id""#, Expression)
        ])
    );
    assert_eq!(
        renamed.predicate.as_deref(),
        Some(r#""the ""text""" IS NOT NULL"#)
    );

    for key in [&written, &renamed] {
        assert_eq!(key.columns, ["body", "id", "title"]);
    }
}
