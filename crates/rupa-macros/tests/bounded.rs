//! Bounded text and bytes keep their length in the entity's column metadata.

use rupa::core::ir::{BinOp, ExprNode};
use rupa::{Value, VarBinary, VarChar};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Profile {
    theme: String,
}
use rupa::core::schema::{ColumnDef, ColumnType, Gin, Index, IndexColumn, IndexKind};
use rupa::prelude::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "accounts")]
struct Account {
    #[id(generated)]
    id: i64,
    email: VarChar<255>,
    nickname: Option<VarChar<16>>,
    bio: String,
    profile: Profile,
    labels: Vec<String>,
    prefs: Option<Profile>,
    raw: serde_json::Value,
    digest: [u8; 32],
    key: VarBinary<16>,
    salt: Option<VarBinary<8>>,
}

/// The operator and bound value of `cond`, if it compares with a parameter.
fn operand(cond: &Expr<bool>) -> Option<(BinOp, &Value)> {
    match cond.node() {
        ExprNode::Binary(op, _, rhs) => match &**rhs {
            ExprNode::Param(value) => Some((*op, value)),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn varchar_fields_declare_their_length_in_the_schema() {
    let columns: Vec<_> = Account::COLUMNS.iter().map(ColumnDef::from_meta).collect();

    assert_eq!(
        columns[1],
        ColumnDef::new("email", ColumnType::VarChar(255))
    );
    assert_eq!(
        columns[2],
        ColumnDef::new("nickname", ColumnType::VarChar(16)).nullable()
    );
    assert_eq!(columns[3], ColumnDef::new("bio", ColumnType::Text));
}

#[test]
fn handles_carry_the_length_into_indexes() {
    assert_eq!(
        Index::on("accounts_email", Account::EMAIL)
            .columns()
            .copied()
            .collect::<Vec<_>>(),
        [IndexColumn {
            table: Some(Account::TABLE),
            ..IndexColumn::new("email", ColumnType::VarChar(255))
        }]
    );
    assert_eq!(
        Index::on("accounts_bio", Account::BIO)
            .columns()
            .copied()
            .collect::<Vec<_>>(),
        [IndexColumn {
            table: Some(Account::TABLE),
            ..IndexColumn::new("bio", ColumnType::Text)
        }]
    );
}

#[test]
fn varchar_values_compare_in_queries() {
    let email = VarChar::<255>::new("ada@example.com").expect("short enough");
    let _ = select::<Account>().filter(Account::EMAIL.eq(email));
}

#[test]
fn varchar_columns_compare_with_text_without_wrapping() {
    let long = "far longer than sixteen characters";
    let listed = Account::EMAIL.in_(["a", "b"]);
    let excluded = Account::NICKNAME.not_in([String::from("c")]);

    assert_eq!(
        operand(&Account::EMAIL.eq("ada@example.com")),
        Some((BinOp::Eq, &Value::Text("ada@example.com".into())))
    );
    assert_eq!(
        operand(&Account::NICKNAME.ne(long)),
        Some((BinOp::Ne, &Value::Text(long.into())))
    );
    assert_eq!(
        operand(&Account::EMAIL.ge(String::from("m"))),
        Some((BinOp::Ge, &Value::Text("m".into())))
    );
    assert!(matches!(listed.node(), ExprNode::In { list, negated: false, .. } if list.len() == 2));
    assert!(matches!(
        excluded.node(),
        ExprNode::In { negated: true, .. }
    ));
}

#[test]
fn binary_fields_declare_their_length_in_the_schema() {
    let columns: Vec<_> = Account::COLUMNS.iter().map(ColumnDef::from_meta).collect();

    assert_eq!(columns[8], ColumnDef::new("digest", ColumnType::Binary(32)));
    assert_eq!(columns[9], ColumnDef::new("key", ColumnType::VarBinary(16)));
    assert_eq!(
        columns[10],
        ColumnDef::new("salt", ColumnType::VarBinary(8)).nullable()
    );
    assert_eq!(
        Index::on("accounts_digest", Account::DIGEST)
            .columns()
            .map(|c| c.ty)
            .collect::<Vec<_>>(),
        [ColumnType::Binary(32)]
    );
}

#[test]
fn binary_columns_compare_with_bytes() {
    let key = VarBinary::<16>::new([1, 2]).expect("short enough");

    assert_eq!(
        operand(&Account::DIGEST.eq([7; 32])),
        Some((BinOp::Eq, &Value::Bytes(vec![7; 32])))
    );
    assert_eq!(
        operand(&Account::KEY.eq(&key)),
        Some((BinOp::Eq, &Value::Bytes(vec![1, 2])))
    );
    assert_eq!(
        operand(&Account::SALT.eq(&[3u8, 4][..])),
        Some((BinOp::Eq, &Value::Bytes(vec![3, 4])))
    );
    assert_eq!(
        operand(&Account::KEY.lt(vec![9u8; 20])),
        Some((BinOp::Lt, &Value::Bytes(vec![9; 20])))
    );
    assert_eq!(
        operand(&Account::DIGEST.eq(&[7u8; 32][..])),
        Some((BinOp::Eq, &Value::Bytes(vec![7; 32])))
    );
    assert_eq!(
        operand(&Account::DIGEST.ne(vec![1u8, 2])),
        Some((BinOp::Ne, &Value::Bytes(vec![1, 2])))
    );
}

#[test]
fn gin_accepts_every_json_column_without_user_impls() {
    let index = Gin::on("accounts_profile", Account::PROFILE)
        .and(Account::LABELS)
        .and(Account::PREFS)
        .and(Account::RAW)
        .build();

    assert_eq!(index.kind, Gin::METHOD);
    assert_eq!(
        index.columns().map(|c| c.name).collect::<Vec<_>>(),
        ["profile", "labels", "prefs", "raw"]
    );
}
