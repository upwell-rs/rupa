//! The conformance entities over scalar and keyed columns, derived.

use chrono::{DateTime, Utc};
use rupa::prelude::*;
use rupa::{Decimal, VarBinary, VarChar};

use super::Meta;

/// Scalar, nullable, timestamp and JSON columns; ids chosen by the caller.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "items",
    schema = "conformance",
    get,
    insert,
    update_columns,
    delete,
    update
)]
pub struct Item {
    #[id]
    pub id: i64,
    pub name: String,
    pub label: Option<String>,
    pub qty: i32,
    pub active: bool,
    #[column(name = "created")]
    pub created_at: DateTime<Utc>,
    #[column(json)]
    pub meta: Meta,
    #[column(json)]
    pub extra: Option<Meta>,
}

rupa::table!(
    /// The `items` table as a migration sees it: no row type, a subset of its columns.
    pub ItemRows = "conformance"."items" {
        #[id]
        id: i64,
        name: String,
        label: Option<String>,
        qty: i32,
        active: bool,
        #[column(json)]
        meta: Meta,
    }
);

rupa::table!(
    /// The `items` table as a data-shifting migration reads it: a row type
    /// for a subset of its columns.
    #[derive(Debug, Clone, PartialEq)]
    pub Stock = "conformance"."items" as StockRow {
        #[id]
        id: i64,
        name: String,
        qty: i32,
    }
);

/// An entity whose id the database generates. It is its own insert and
/// update shape too, to cover whole-row writes; [`NewNote`] and
/// [`NotePatch`] are the subset shapes.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "notes", schema = "conformance", get, insert, delete, update)]
pub struct Note {
    #[id(generated)]
    pub id: i64,
    pub title: String,
    pub body: Option<String>,
    pub pinned: bool,
}

/// Typed insert input for [`Note`]: no id.
#[derive(Debug, Clone, Insertable)]
#[insertable(entity = Note)]
pub struct NewNote {
    pub title: String,
    pub pinned: bool,
}

/// Partial update of one note.
#[derive(Debug, Clone, Updatable)]
#[updatable(entity = Note)]
pub struct NotePatch {
    #[id]
    pub id: i64,
    pub body: Option<Option<String>>,
    pub pinned: Option<bool>,
}

/// Partial update without an id, applied to a filter.
#[derive(Debug, Clone, Updatable)]
#[updatable(entity = Note)]
pub struct SetPinned {
    pub pinned: Option<bool>,
}

/// A review of an [`Item`], for joins.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "reviews", schema = "conformance", insert)]
pub struct Review {
    #[id]
    pub id: i64,
    #[column(references = Item)]
    pub item_id: i64,
    pub stars: i32,
    pub comment: Option<String>,
}

/// A label of an [`Item`], whose foreign key every schema declares (the
/// memory backend enforces it once told to), for constraint errors. The SQL
/// schemas also check that the name is not empty
/// (`labels_name_not_empty`), which the memory backend does not.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "labels",
    schema = "conformance",
    insert,
    update_columns,
    delete,
    update
)]
pub struct Label {
    #[id]
    pub id: i64,
    #[column(references = Item)]
    pub item_id: i64,
    pub name: String,
}

/// Bounded text, bounded bytes and fixed-length bytes; ids chosen by the
/// caller.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "tokens", schema = "conformance", insert)]
pub struct Token {
    #[id]
    pub id: i64,
    pub slug: VarChar<16>,
    pub digest: [u8; 4],
    pub secret: VarBinary<8>,
    pub salt: Option<VarBinary<8>>,
}

/// Exact decimals of three shapes: SQLite stores them as scaled integers.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "prices", schema = "conformance", insert, delete)]
pub struct Price {
    #[id]
    pub id: i64,
    pub amount: Decimal<6, 2>,
    pub wide: Decimal<18, 4>,
    pub ratio: Option<Decimal<5, 5>>,
}

/// A setting, for upserts: a generated id and a named unique key over
/// `(stack, key)`, declared complete so MySQL can upsert on it.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "settings",
    schema = "conformance",
    unique_keys("settings_stack_key" = (stack, key)),
    get,
    insert,
    update_columns
)]
pub struct Setting {
    #[id(generated)]
    pub id: i64,
    pub stack: String,
    pub key: String,
    pub value: String,
    pub hits: i64,
}

/// Typed upsert input for [`Setting`]: no id.
#[derive(Debug, Clone, Insertable)]
#[insertable(entity = Setting)]
pub struct NewSetting {
    pub stack: String,
    pub key: String,
    pub value: String,
    pub hits: i64,
}

impl NewSetting {
    /// A setting of `stack` with one hit.
    pub fn new(stack: &str, key: &str, value: &str) -> Self {
        Self {
            stack: stack.into(),
            key: key.into(),
            value: value.into(),
            hits: 1,
        }
    }
}

/// A stack, keyed by its name: a text id, looked up with `&str`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "stacks", schema = "conformance", get, insert, delete)]
pub struct Stack {
    #[id]
    pub name: String,
    pub title: String,
}

/// A blob, keyed by bounded bytes: a byte id, looked up with `&[u8]`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "blobs", schema = "conformance", get, insert, delete)]
pub struct Blob {
    #[id]
    pub digest: VarBinary<8>,
    pub size: i32,
}

/// A setting keyed by its stack and its own key: a composite id, looked up
/// with `(&str, &str)`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "entries",
    schema = "conformance",
    unique_keys(),
    get,
    insert,
    update_columns,
    delete,
    update
)]
pub struct Entry {
    #[id]
    pub stack: VarChar<64>,
    #[id]
    pub key: VarChar<64>,
    pub value: String,
    pub hits: i64,
}

impl Entry {
    /// An entry of `stack` with one hit.
    pub fn new(stack: &str, key: &str, value: &str) -> Self {
        Self {
            stack: VarChar::new(stack).expect("a stack fits"),
            key: VarChar::new(key).expect("a key fits"),
            value: value.into(),
            hits: 1,
        }
    }
}
