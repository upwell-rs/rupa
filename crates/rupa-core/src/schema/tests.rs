//! Tests of the schema data: what an entity's columns, keys and relations become.

use super::*;
use crate::column::{Column, ColumnMeta, Generated, Scalar, ScalarCodec, StorageKind, column_meta};
use crate::custom::CustomType;
use crate::entity::{Entity, FromRow, Relation};
use crate::error::ResultError;
use crate::ir::TableRef;
use crate::row::Row;
use crate::value::{SqlType, Value};
use crate::varchar::VarChar;

/// A hand-written entity with an identity key and a foreign key.
struct Post {
    id: i64,
}

impl Post {
    const TITLE: Column<Post, String, Scalar> =
        Column::scalar_in(<Post as Relation>::TABLE, "title");
    const AUTHOR: Column<Post, Option<i64>, Scalar> =
        Column::scalar_in(<Post as Relation>::TABLE, "author_id");
    const SLUG: Column<Post, VarChar<40>, Scalar> =
        Column::scalar_in(<Post as Relation>::TABLE, "slug");
}

const AUTHORS: Reference = Reference {
    table: TableRef::new("authors"),
    columns: &["id"],
};

impl FromRow for Post {
    fn from_row(_row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Self { id: 0 })
    }
}

impl Relation for Post {
    const TABLE: TableRef = TableRef::with_schema("blog", "posts");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id")
            .primary_key()
            .generated(Generated::Identity),
        column_meta::<String, ScalarCodec<String>>("title", "title"),
        column_meta::<Option<i64>, ScalarCodec<Option<i64>>>("author", "author_id")
            .references(AUTHORS),
    ];
}

impl Entity for Post {
    type Id = i64;
    type IdRef<'a> = &'a i64;

    fn id(&self) -> &i64 {
        &self.id
    }

    fn to_values(&self) -> Vec<Value> {
        Vec::new()
    }
}

#[test]
fn an_entity_describes_its_table() {
    let table = Table::of::<Post>();

    assert_eq!(table.table, TableRef::with_schema("blog", "posts"));
    assert_eq!(
        table.columns,
        [
            ColumnDef::new("id", ColumnType::BigInt).identity(),
            ColumnDef::new("title", ColumnType::Text),
            ColumnDef::new("author_id", ColumnType::BigInt).nullable(),
        ]
    );
    assert_eq!(table.primary_key, ["id"]);
    assert_eq!(
        table.foreign_keys,
        [ForeignKey::new(["author_id"], AUTHORS)]
    );
    assert_eq!(StorageKind::Scalar, Post::TITLE.kind());
}

#[test]
fn entity_tables_can_be_adjusted() {
    let table = Table::of::<Post>()
        .column(ColumnDef::of(Post::TITLE).ty(ColumnType::VarChar(200)))
        .without("author_id")
        .column(
            ColumnDef::new("draft", ColumnType::Bool)
                .default(ColumnDefault::Value(Value::Bool(true))),
        );

    assert_eq!(
        table
            .columns
            .iter()
            .map(|c| (c.name, c.ty))
            .collect::<Vec<_>>(),
        [
            ("id", ColumnType::BigInt),
            ("title", ColumnType::VarChar(200)),
            ("draft", ColumnType::Bool),
        ]
    );
    assert!(table.foreign_keys.is_empty());
}

#[test]
fn column_handles_describe_their_columns() {
    assert_eq!(
        ColumnDef::of(Post::AUTHOR),
        ColumnDef::new("author_id", ColumnType::BigInt).nullable()
    );
    assert_eq!(
        ForeignKey::to::<Post>(["post_id"])
            .on_delete(ReferentialAction::Cascade)
            .references,
        Reference {
            table: Post::TABLE,
            columns: &["id"],
        }
    );
}

#[test]
fn bounded_text_declares_its_length() {
    assert_eq!(
        column::<VarChar<256>>("email"),
        ColumnDef::new("email", ColumnType::VarChar(256))
    );
    assert_eq!(
        column::<Option<VarChar<16>>>("code"),
        ColumnDef::new("code", ColumnType::VarChar(16)).nullable()
    );
    assert_eq!(
        ColumnDef::of(Post::SLUG),
        ColumnDef::new("slug", ColumnType::VarChar(40))
    );
    assert_eq!(Post::SLUG.meta("slug").column_type, ColumnType::VarChar(40));
    assert_eq!(column::<String>("title").ty, ColumnType::Text);
}

#[test]
fn definitions_carry_comments() {
    const TITLE: ColumnDef = ColumnDef::of(Post::TITLE).comment("The headline");

    let plain = Table::of::<Post>();
    let commented = Table::of::<Post>().column(TITLE).comment("Blog posts");

    assert_eq!(plain.comment, None);
    assert!(plain.columns.iter().all(|column| column.comment.is_none()));
    assert_eq!(commented.comment, Some("Blog posts"));
    assert_eq!(
        commented
            .columns
            .iter()
            .map(|column| (column.name, column.comment))
            .collect::<Vec<_>>(),
        [
            ("id", None),
            ("title", Some("The headline")),
            ("author_id", None),
        ]
    );
}

#[test]
fn column_types_are_compared_in_constants() {
    static STATUS: CustomType = CustomType::enumeration(&["new"]);
    static OTHER: CustomType = CustomType::enumeration(&["paid"]);
    static SHORT: CustomType = CustomType::array(SqlType::Text, ColumnType::VarChar(8));
    static LONG: CustomType = CustomType::array(SqlType::Text, ColumnType::VarChar(9));
    let types = [
        ColumnType::Bool,
        ColumnType::SmallInt,
        ColumnType::Int,
        ColumnType::BigInt,
        ColumnType::Real,
        ColumnType::Double,
        ColumnType::Decimal {
            precision: 10,
            scale: 2,
        },
        ColumnType::Decimal {
            precision: 10,
            scale: 3,
        },
        ColumnType::Text,
        ColumnType::VarChar(8),
        ColumnType::VarChar(9),
        ColumnType::Bytes,
        ColumnType::VarBinary(8),
        ColumnType::VarBinary(9),
        ColumnType::Binary(8),
        ColumnType::Binary(9),
        ColumnType::Uuid,
        ColumnType::Date,
        ColumnType::Time,
        ColumnType::Timestamp,
        ColumnType::TimestampTz,
        ColumnType::Json,
        ColumnType::Custom(&STATUS),
        ColumnType::Custom(&OTHER),
        ColumnType::Custom(&SHORT),
        ColumnType::Custom(&LONG),
    ];

    for (i, ty) in types.into_iter().enumerate() {
        for (j, other) in types.into_iter().enumerate() {
            assert_eq!(ty.same(other), i == j, "{ty:?} and {other:?}");
        }
    }
}
