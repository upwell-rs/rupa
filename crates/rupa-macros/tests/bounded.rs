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

/// An account with bounded text beside unbounded text and JSON.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "accounts")]
struct Account {
    #[id(generated)]
    id: i64,
    email: VarChar<255>,
    nickname: Option<VarChar<16>>,
    bio: String,
    #[column(json)]
    profile: Profile,
    #[column(json)]
    labels: Vec<String>,
    #[column(json)]
    prefs: Option<Profile>,
    #[column(json)]
    raw: serde_json::Value,
    digest: [u8; 32],
    key: VarBinary<16>,
    salt: Option<VarBinary<8>>,
}

/// The schema column of the account field stored as `name`.
fn column(name: &str) -> ColumnDef {
    Account::COLUMNS
        .iter()
        .map(ColumnDef::from_meta)
        .find(|column| column.name == name)
        .unwrap_or_else(|| panic!("an account column named `{name}`"))
}

/// The operator and bound value of `cond`, if it compares with a parameter.
fn operand<S>(cond: &Expr<bool, S>) -> Option<(BinOp, &Value)> {
    match cond.node() {
        ExprNode::Binary(op, _, rhs) => match &**rhs {
            ExprNode::Value(value) => Some((*op, value)),
            _ => None,
        },
        _ => None,
    }
}

#[test]
fn varchar_fields_declare_their_length_in_the_schema() {
    assert_eq!(
        column("email"),
        ColumnDef::new("email", ColumnType::VarChar(255))
    );
    assert_eq!(
        column("nickname"),
        ColumnDef::new("nickname", ColumnType::VarChar(16)).nullable()
    );
    assert_eq!(column("bio"), ColumnDef::new("bio", ColumnType::Text));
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
    assert_eq!(
        column("digest"),
        ColumnDef::new("digest", ColumnType::Binary(32))
    );
    assert_eq!(
        column("key"),
        ColumnDef::new("key", ColumnType::VarBinary(16))
    );
    assert_eq!(
        column("salt"),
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
        Some((BinOp::Eq, &Value::Bytes(vec![7; 32].into())))
    );
    assert_eq!(
        operand(&Account::KEY.eq(&key)),
        Some((BinOp::Eq, &Value::Bytes(vec![1, 2].into())))
    );
    assert_eq!(
        operand(&Account::SALT.eq(&[3u8, 4][..])),
        Some((BinOp::Eq, &Value::Bytes(vec![3, 4].into())))
    );
    assert_eq!(
        operand(&Account::KEY.lt(vec![9u8; 20])),
        Some((BinOp::Lt, &Value::Bytes(vec![9; 20].into())))
    );
    assert_eq!(
        operand(&Account::DIGEST.eq(&[7u8; 32][..])),
        Some((BinOp::Eq, &Value::Bytes(vec![7; 32].into())))
    );
    assert_eq!(
        operand(&Account::DIGEST.ne(vec![1u8, 2])),
        Some((BinOp::Ne, &Value::Bytes(vec![1, 2].into())))
    );
}

/// `assert()` resolves only while `Self` is not an expression of type `B`:
/// with an `IntoExpr<B>` impl both impls below apply and the marker is
/// ambiguous, so the test stops compiling.
trait NotAnExpression<B, Marker> {
    fn assert() {}
}

impl<T: ?Sized, B> NotAnExpression<B, ()> for T {}

struct Implemented;

impl<T: ?Sized + rupa::core::IntoExpr<B>, B> NotAnExpression<B, Implemented> for T {}

/// The bytes that compare with binary columns are no write expressions, so
/// `set_expr` takes only a checked `[u8; N]` or `VarBinary<N>`.
#[test]
fn binary_writes_take_only_checked_values() {
    <&[u8] as NotAnExpression<[u8; 32], _>>::assert();
    <Vec<u8> as NotAnExpression<[u8; 32], _>>::assert();
    <[u8; 9] as NotAnExpression<[u8; 32], _>>::assert();
    <&[u8] as NotAnExpression<VarBinary<16>, _>>::assert();
    <Vec<u8> as NotAnExpression<VarBinary<16>, _>>::assert();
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
