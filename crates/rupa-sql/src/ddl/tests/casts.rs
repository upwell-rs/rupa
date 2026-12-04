use rupa_core::ir::ExprNode;
use rupa_core::schema::{DdlExpr, IndexExpr};

use super::expressions::{DIALECTS, call, column, refused};
use super::*;
use crate::ExprRefusal;

fn cast(node: ExprNode, len: u32) -> ExprNode {
    ExprNode::VarCharCast(Box::new(node), len)
}

/// An index over `node`, typed as the expression's Rust type would type it.
fn on(node: ExprNode, ty: ColumnType) -> Index {
    Index {
        parts: vec![
            IndexExpr {
                expr: DdlExpr::new(node),
                ty,
            }
            .into(),
        ],
        ..index("notes_cast", BTree::METHOD, [])
    }
    .unique()
}

#[test]
fn bounded_casts_render_per_dialect_and_keep_the_first_n_characters() {
    let index = on(
        cast(call("lower", vec![column("body")]), 64),
        ColumnType::VarChar(64),
    );

    assert_eq!(
        ok(&SchemaOp::CreateIndex(index)),
        [
            r#"CREATE UNIQUE INDEX "notes_cast" ON "app"."notes" ((CAST(lower("body") AS varchar(64))))"#,
            "CREATE UNIQUE INDEX `notes_cast` ON `app`.`notes` \
             ((CAST(LEFT(lower(`body`), 64) AS CHAR(64) CHARACTER SET utf8mb4)))",
            r#"CREATE UNIQUE INDEX "app"."notes_cast" ON "notes" ((substr(lower("body"), 1, 64)))"#,
        ]
    );
}

#[test]
fn a_cast_operand_goes_through_the_ddl_checks() {
    for (node, reason) in [
        (
            call("count", vec![column("n")]),
            ExprRefusal::Aggregate { function: "count" },
        ),
        (
            call("current_timestamp", vec![]),
            ExprRefusal::Volatile {
                function: "current_timestamp",
            },
        ),
    ] {
        let index = on(cast(node, 8), ColumnType::VarChar(8));

        for (dialect, rendered) in DIALECTS.into_iter().zip(all(&SchemaOp::CreateIndex(index))) {
            assert_eq!(
                schema_error(rendered),
                refused("notes_cast", dialect, reason),
                "{dialect:?}"
            );
        }
    }
}

#[test]
fn mysql_indexes_a_bounded_cast_and_refuses_unbounded_text_naming_both_remedies() {
    let bounded = on(
        cast(call("lower", vec![column("body")]), 64),
        ColumnType::VarChar(64),
    );
    let unbounded = on(call("lower", vec![column("body")]), ColumnType::Text);

    let refusal_of_unbounded = render_schema(&SchemaOp::CreateIndex(unbounded), &MySql)
        .expect_err("unbounded text is refused on MySQL");

    assert!(render_schema(&SchemaOp::CreateIndex(bounded), &MySql).is_ok());
    assert_eq!(
        schema_of(refusal_of_unbounded),
        refusal(
            "notes_cast",
            DialectId::MySql,
            IndexRefusal::UnboundedExpr {
                ty: ColumnType::Text
            }
        )
    );

    let message = IndexRefusal::UnboundedExpr {
        ty: ColumnType::Text,
    }
    .to_string();

    assert!(message.contains("`VarChar<N>` inputs"), "{message}");
    assert!(message.contains("`.cast::<VarChar<N>>()`"), "{message}");
    assert!(
        !IndexRefusal::UnboundedExpr {
            ty: ColumnType::Json
        }
        .to_string()
        .contains("cast"),
    );
}
