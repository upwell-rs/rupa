//! A hand-written entity, as a user would write one without `#[derive(Entity)]`.
//! Shared by rupa-core's tests and rupa-sql's snapshot tests (via `#[path]`).
#![allow(dead_code)]

use chrono::{DateTime, Utc};
use rupa_core::column::{JsonCodec, NullableJsonCodec, ScalarCodec, column_meta};
use rupa_core::ir::TableRef;
use rupa_core::key::{IdArg, KeyError, KeyWriter};
use rupa_core::value::ValueRef;
use rupa_core::{
    CanDelete, CanGet, CanInsert, CanUpdateColumns, Column, ColumnMeta, Entity, FromRow,
    Insertable, JsonKind, Keyed, Relation, ResultError, Row, Scalar, Updatable, Value,
};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Prefs {
    pub theme: String,
    pub beta: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct User {
    pub id: i64,
    pub email: String,
    pub nickname: Option<String>,
    pub active: bool,
    pub created_at: DateTime<Utc>,
    pub prefs: Prefs,
    pub old_prefs: Option<Prefs>,
}

impl User {
    pub const ID: Column<User, i64, Scalar> = Column::scalar_in(<User as Relation>::TABLE, "id");
    pub const EMAIL: Column<User, String, Scalar> =
        Column::scalar_in(<User as Relation>::TABLE, "email");
    pub const NICKNAME: Column<User, Option<String>, Scalar> =
        Column::scalar_in(<User as Relation>::TABLE, "nickname");
    pub const ACTIVE: Column<User, bool, Scalar> =
        Column::scalar_in(<User as Relation>::TABLE, "active");
    pub const CREATED_AT: Column<User, DateTime<Utc>, Scalar> =
        Column::scalar_in(<User as Relation>::TABLE, "created");
    pub const PREFS: Column<User, Prefs, JsonKind> =
        Column::json_in(<User as Relation>::TABLE, "prefs");
    pub const OLD_PREFS: Column<User, Option<Prefs>, JsonKind> =
        Column::nullable_json_in(<User as Relation>::TABLE, "old_prefs");

    pub fn sample() -> Self {
        User {
            id: 7,
            email: "a@b.c".into(),
            nickname: None,
            active: true,
            created_at: DateTime::from_timestamp(1_700_000_000, 0).unwrap(),
            prefs: Prefs {
                theme: "dark".into(),
                beta: true,
            },
            old_prefs: None,
        }
    }
}

const USER_COLUMNS: [ColumnMeta; 7] = [
    column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key(),
    column_meta::<String, ScalarCodec<String>>("email", "email"),
    column_meta::<Option<String>, ScalarCodec<Option<String>>>("nickname", "nickname"),
    column_meta::<bool, ScalarCodec<bool>>("active", "active"),
    column_meta::<DateTime<Utc>, ScalarCodec<DateTime<Utc>>>("created_at", "created"),
    column_meta::<Prefs, JsonCodec<Prefs>>("prefs", "prefs"),
    column_meta::<Option<Prefs>, NullableJsonCodec<Prefs>>("old_prefs", "old_prefs"),
];

impl FromRow for User {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        Ok(User {
            id: Self::ID.read(row, 0)?,
            email: Self::EMAIL.read(row, 1)?,
            nickname: Self::NICKNAME.read(row, 2)?,
            active: Self::ACTIVE.read(row, 3)?,
            created_at: Self::CREATED_AT.read(row, 4)?,
            prefs: Self::PREFS.read(row, 5)?,
            old_prefs: Self::OLD_PREFS.read(row, 6)?,
        })
    }
}

impl Relation for User {
    const TABLE: TableRef =
        TableRef::with_schema("app", "users").with_primary_key(&<User as Relation>::ID_COLUMNS);
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &USER_COLUMNS;
}

impl Entity for User {
    type Id = i64;
    type IdRef<'a> = &'a i64;

    fn id(&self) -> &i64 {
        &self.id
    }

    fn to_values(&self) -> Vec<Value> {
        vec![
            Self::ID.encode(&self.id),
            Self::EMAIL.encode(&self.email),
            Self::NICKNAME.encode(&self.nickname),
            Self::ACTIVE.encode(&self.active),
            Self::CREATED_AT.encode(&self.created_at),
            Self::PREFS.encode(&self.prefs),
            Self::OLD_PREFS.encode(&self.old_prefs),
        ]
    }
}

// Entity capabilities and whole-row write shapes, written by hand.

impl CanGet for User {}

impl CanInsert for User {}

impl CanUpdateColumns for User {}

impl CanDelete for User {}

impl User {
    /// Every value but the id, borrowed where the column allows.
    fn row_values(&self) -> [ValueRef<'_>; 6] {
        [
            Self::EMAIL.encode_ref(&self.email),
            Self::NICKNAME.encode_ref(&self.nickname),
            Self::ACTIVE.encode_ref(&self.active),
            Self::CREATED_AT.encode_ref(&self.created_at),
            Self::PREFS.encode_ref(&self.prefs),
            Self::OLD_PREFS.encode_ref(&self.old_prefs),
        ]
    }
}

impl Insertable<User> for User {
    const INSERT_COLUMNS: &'static [&'static str] = &[
        "id",
        "email",
        "nickname",
        "active",
        "created",
        "prefs",
        "old_prefs",
    ];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        std::iter::once(Self::ID.encode_ref(&self.id)).chain(self.row_values())
    }
}

impl Updatable<User> for User {
    const SET_COLUMNS: &'static [&'static str] = &[
        "email",
        "nickname",
        "active",
        "created",
        "prefs",
        "old_prefs",
    ];

    type Key = Keyed<i64>;

    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        self.id.write_key(key)
    }

    fn update_values(&self) -> impl Iterator<Item = Option<ValueRef<'_>>> {
        self.row_values().into_iter().map(Some)
    }
}

/// A second hand-written entity: a post of a user, for subqueries over
/// two tables.
#[derive(Debug, Clone, PartialEq)]
pub struct Post {
    pub id: i64,
    pub user_id: i64,
    pub title: String,
}

impl Post {
    pub const ID: Column<Post, i64, Scalar> = Column::scalar_in(<Post as Relation>::TABLE, "id");
    pub const USER_ID: Column<Post, i64, Scalar> =
        Column::scalar_in(<Post as Relation>::TABLE, "user_id");
    pub const TITLE: Column<Post, String, Scalar> =
        Column::scalar_in(<Post as Relation>::TABLE, "title");
}

const POST_COLUMNS: [ColumnMeta; 3] = [
    column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key(),
    column_meta::<i64, ScalarCodec<i64>>("user_id", "user_id"),
    column_meta::<String, ScalarCodec<String>>("title", "title"),
];

impl FromRow for Post {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Post {
            id: Self::ID.read(row, 0)?,
            user_id: Self::USER_ID.read(row, 1)?,
            title: Self::TITLE.read(row, 2)?,
        })
    }
}

impl Relation for Post {
    const TABLE: TableRef =
        TableRef::with_schema("app", "posts").with_primary_key(&<Post as Relation>::ID_COLUMNS);
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &POST_COLUMNS;
}

impl Entity for Post {
    type Id = i64;
    type IdRef<'a> = &'a i64;

    fn id(&self) -> &i64 {
        &self.id
    }

    fn to_values(&self) -> Vec<Value> {
        vec![
            Self::ID.encode(&self.id),
            Self::USER_ID.encode(&self.user_id),
            Self::TITLE.encode(&self.title),
        ]
    }
}

impl CanInsert for Post {}

impl CanDelete for Post {}

impl CanUpdateColumns for Post {}
