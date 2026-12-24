//! The conformance entities, derived.

use chrono::{DateTime, Utc};
use rupa::core::__deps::bytes::Bytes;
use rupa::prelude::*;
use rupa::{Decimal, Json, VarBinary, VarChar};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Meta {
    pub score: i64,
    pub flag: bool,
    pub tags: Vec<String>,
    pub nested: Option<Nested>,
    pub note: Option<String>,
}

impl Meta {
    /// A document with `tags`, flagged when its score is positive.
    pub fn new(score: i64, tags: &[&str]) -> Self {
        Self {
            score,
            flag: score > 0,
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
            nested: Some(Nested { k: "k".into() }),
            note: None,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Nested {
    pub k: String,
}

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

/// Typed JSON documents: `Json<T>` columns, one nullable and one
/// whose document may be JSON `null`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "documents",
    schema = "conformance",
    unique_keys(),
    insert,
    update_columns,
    update
)]
pub struct Document {
    #[id]
    pub id: i64,
    pub body: Json<Meta>,
    pub previous: Option<Json<Meta>>,
    pub note: Json<Option<String>>,
}

/// The rows of [`Document`] with its JSON columns marked `#[column(json)]`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "documents",
    schema = "conformance",
    unique_keys(),
    insert,
    update_columns,
    delete
)]
pub struct MarkedDocument {
    #[id]
    pub id: i64,
    #[column(json)]
    pub body: Meta,
    #[column(json)]
    pub previous: Option<Meta>,
    #[column(json)]
    pub note: String,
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

/// A file whose bytes are `Vec<u8>`: an id, a value of any length and a
/// nullable one.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "files",
    schema = "conformance",
    get,
    insert,
    update_columns,
    delete
)]
pub struct File {
    #[id]
    pub path: Vec<u8>,
    pub body: Vec<u8>,
    pub preview: Option<Vec<u8>>,
}

/// The same table as [`File`], its bytes [`Bytes`].
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "files",
    schema = "conformance",
    get,
    insert,
    update_columns,
    delete
)]
pub struct SharedFile {
    #[id]
    pub path: Bytes,
    pub body: Bytes,
    pub preview: Option<Bytes>,
}

/// A file made of borrowed bytes, for either entity.
#[derive(Insertable)]
#[insertable(entity = SharedFile)]
pub struct NewFile<'a> {
    pub path: &'a [u8],
    pub body: &'a Vec<u8>,
    pub preview: Option<&'a Bytes>,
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

/// Postgres schema for the conformance entities. Drops and recreates.
pub const POSTGRES_DDL: &str = concat!(
    r#"
DROP SCHEMA IF EXISTS conformance CASCADE;
CREATE SCHEMA conformance;
CREATE TABLE conformance.items (
    id      bigint PRIMARY KEY,
    name    text NOT NULL,
    label   text,
    qty     integer NOT NULL,
    active  boolean NOT NULL,
    created timestamptz NOT NULL,
    meta    jsonb NOT NULL,
    extra   jsonb
);
CREATE TABLE conformance.notes (
    id      bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    title   text NOT NULL,
    body    text,
    pinned  boolean NOT NULL
);
CREATE TABLE conformance.reviews (
    id      bigint PRIMARY KEY,
    item_id bigint NOT NULL,
    stars   integer NOT NULL,
    comment text
);
CREATE TABLE conformance.tokens (
    id      bigint PRIMARY KEY,
    slug    varchar(16) NOT NULL,
    digest  bytea NOT NULL CHECK (octet_length(digest) = 4),
    secret  bytea NOT NULL CHECK (octet_length(secret) <= 8),
    salt    bytea CHECK (octet_length(salt) <= 8)
);
CREATE TABLE conformance.documents (
    id       bigint PRIMARY KEY,
    body     jsonb NOT NULL,
    previous jsonb,
    note     jsonb NOT NULL
);
CREATE TABLE conformance.prices (
    id      bigint PRIMARY KEY,
    amount  numeric(6, 2) NOT NULL,
    wide    numeric(18, 4) NOT NULL,
    ratio   numeric(5, 5)

);
CREATE TABLE conformance.settings (
    id      bigint GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY,
    stack   text NOT NULL,
    key     text NOT NULL,
    value   text NOT NULL,
    hits    bigint NOT NULL,
    CONSTRAINT settings_stack_key UNIQUE (stack, key)
);
CREATE TABLE conformance.stacks (
    name    text PRIMARY KEY,
    title   text NOT NULL
);
CREATE TABLE conformance.blobs (
    digest  bytea PRIMARY KEY CHECK (octet_length(digest) <= 8),
    size    integer NOT NULL
);
CREATE TABLE conformance.files (
    path    bytea PRIMARY KEY,
    body    bytea NOT NULL,
    preview bytea
);
CREATE TABLE conformance.entries (
    stack   varchar(64) NOT NULL,
    key     varchar(64) NOT NULL,
    value   text NOT NULL,
    hits    bigint NOT NULL,
    PRIMARY KEY (stack, key)
);
CREATE TABLE conformance.labels (
    id      bigint PRIMARY KEY,
    item_id bigint NOT NULL REFERENCES conformance.items (id),
    name    text NOT NULL,
    CONSTRAINT labels_name_not_empty CHECK (name <> '')
);
"#,
    include_str!("enum_fixture/postgres.sql"),
    include_str!("composite_fixture/postgres.sql"),
    include_str!("array_fixture/postgres.sql"),
    include_str!("set_fixture/postgres.sql")
);

/// MySQL schema (the `conformance` database). A binary collation gives
/// Postgres-like (case- and accent-sensitive) text comparison and `LIKE`.
/// The length check is named: the pooled harness re-runs this DDL through
/// cached prepared statements, and MySQL loses an unnamed check's generated
/// name when such a statement runs again (error 1059).
pub const MYSQL_DDL: &str = concat!(
    r#"
DROP DATABASE IF EXISTS conformance;
CREATE DATABASE conformance CHARACTER SET utf8mb4 COLLATE utf8mb4_bin;
CREATE TABLE conformance.items (
    id      BIGINT PRIMARY KEY,
    name    VARCHAR(255) NOT NULL,
    label   VARCHAR(255),
    qty     INT NOT NULL,
    active  BOOLEAN NOT NULL,
    created DATETIME(6) NOT NULL,
    meta    JSON NOT NULL,
    extra   JSON
);
CREATE TABLE conformance.notes (
    id      BIGINT AUTO_INCREMENT PRIMARY KEY,
    title   VARCHAR(255) NOT NULL,
    body    TEXT,
    pinned  BOOLEAN NOT NULL
);
CREATE TABLE conformance.reviews (
    id      BIGINT PRIMARY KEY,
    item_id BIGINT NOT NULL,
    stars   INT NOT NULL,
    comment TEXT
);
CREATE TABLE conformance.tokens (
    id      BIGINT PRIMARY KEY,
    slug    VARCHAR(16) NOT NULL,
    digest  VARBINARY(4) NOT NULL CONSTRAINT tokens_digest_length CHECK (length(digest) = 4),
    secret  VARBINARY(8) NOT NULL,
    salt    VARBINARY(8)
);
CREATE TABLE conformance.documents (
    id       BIGINT PRIMARY KEY,
    body     JSON NOT NULL,
    previous JSON,
    note     JSON NOT NULL
);
CREATE TABLE conformance.prices (
    id      BIGINT PRIMARY KEY,
    amount  DECIMAL(6, 2) NOT NULL,
    wide    DECIMAL(18, 4) NOT NULL,
    ratio   DECIMAL(5, 5)

);
CREATE TABLE conformance.settings (
    id      BIGINT AUTO_INCREMENT PRIMARY KEY,
    stack   VARCHAR(64) NOT NULL,
    `key`   VARCHAR(64) NOT NULL,
    `value` VARCHAR(255) NOT NULL,
    hits    BIGINT NOT NULL,
    CONSTRAINT settings_stack_key UNIQUE (stack, `key`)
);
CREATE TABLE conformance.stacks (
    name    VARCHAR(64) PRIMARY KEY,
    title   VARCHAR(255) NOT NULL
);
CREATE TABLE conformance.blobs (
    digest  VARBINARY(8) PRIMARY KEY,
    size    INT NOT NULL
);
CREATE TABLE conformance.files (
    path    VARBINARY(64) PRIMARY KEY,
    body    LONGBLOB NOT NULL,
    preview LONGBLOB
);
CREATE TABLE conformance.entries (
    stack   VARCHAR(64) NOT NULL,
    `key`   VARCHAR(64) NOT NULL,
    `value` VARCHAR(255) NOT NULL,
    hits    BIGINT NOT NULL,
    PRIMARY KEY (stack, `key`)
);
CREATE TABLE conformance.labels (
    id      BIGINT PRIMARY KEY,
    item_id BIGINT NOT NULL,
    name    VARCHAR(255) NOT NULL,
    CONSTRAINT labels_item FOREIGN KEY (item_id) REFERENCES conformance.items (id),
    CONSTRAINT labels_name_not_empty CHECK (name <> '')
);
"#,
    include_str!("enum_fixture/mysql.sql"),
    include_str!("set_fixture/mysql.sql")
);

/// Attaches the `conformance` schema and enforces foreign keys, as the
/// pools do by default; run once per SQLite connection.
pub const SQLITE_ATTACH: &str =
    "PRAGMA foreign_keys = ON; ATTACH DATABASE ':memory:' AS conformance;";

/// SQLite schema (in the attached `conformance` database). Drops and
/// recreates, referencing tables first.
pub const SQLITE_DDL: &str = concat!(
    r#"
DROP TABLE IF EXISTS conformance.labels;
DROP TABLE IF EXISTS conformance.items;
DROP TABLE IF EXISTS conformance.notes;
DROP TABLE IF EXISTS conformance.reviews;
DROP TABLE IF EXISTS conformance.tokens;
DROP TABLE IF EXISTS conformance.documents;
DROP TABLE IF EXISTS conformance.prices;
DROP TABLE IF EXISTS conformance.settings;
DROP TABLE IF EXISTS conformance.stacks;
DROP TABLE IF EXISTS conformance.blobs;
DROP TABLE IF EXISTS conformance.files;
DROP TABLE IF EXISTS conformance.entries;
CREATE TABLE conformance.items (
    id      INTEGER PRIMARY KEY,
    name    TEXT NOT NULL,
    label   TEXT,
    qty     INTEGER NOT NULL,
    active  INTEGER NOT NULL,
    created TEXT NOT NULL,
    meta    TEXT NOT NULL,
    extra   TEXT
);
CREATE TABLE conformance.notes (
    id      INTEGER PRIMARY KEY,
    title   TEXT NOT NULL,
    body    TEXT,
    pinned  INTEGER NOT NULL
);
CREATE TABLE conformance.reviews (
    id      INTEGER PRIMARY KEY,
    item_id INTEGER NOT NULL,
    stars   INTEGER NOT NULL,
    comment TEXT
);
CREATE TABLE conformance.tokens (
    id      INTEGER PRIMARY KEY,
    slug    TEXT NOT NULL CHECK (length(slug) <= 16),
    digest  BLOB NOT NULL CHECK (length(CAST(digest AS BLOB)) = 4),
    secret  BLOB NOT NULL CHECK (length(CAST(secret AS BLOB)) <= 8),
    salt    BLOB CHECK (length(CAST(salt AS BLOB)) <= 8)
);
CREATE TABLE conformance.documents (
    id       INTEGER PRIMARY KEY,
    body     TEXT NOT NULL,
    previous TEXT,
    note     TEXT NOT NULL
);
CREATE TABLE conformance.prices (
    id      INTEGER PRIMARY KEY,
    amount  INTEGER NOT NULL,
    wide    INTEGER NOT NULL,
    ratio   INTEGER

);
CREATE TABLE conformance.settings (
    id      INTEGER PRIMARY KEY,
    stack   TEXT NOT NULL,
    key     TEXT NOT NULL,
    value   TEXT NOT NULL,
    hits    INTEGER NOT NULL,
    CONSTRAINT settings_stack_key UNIQUE (stack, key)
);
CREATE TABLE conformance.stacks (
    name    TEXT PRIMARY KEY,
    title   TEXT NOT NULL
);
CREATE TABLE conformance.blobs (
    digest  BLOB PRIMARY KEY CHECK (length(CAST(digest AS BLOB)) <= 8),
    size    INTEGER NOT NULL
);
CREATE TABLE conformance.files (
    path    BLOB PRIMARY KEY,
    body    BLOB NOT NULL,
    preview BLOB
);
CREATE TABLE conformance.entries (
    stack   TEXT NOT NULL,
    key     TEXT NOT NULL,
    value   TEXT NOT NULL,
    hits    INTEGER NOT NULL,
    PRIMARY KEY (stack, key)
);
CREATE TABLE conformance.labels (
    id      INTEGER PRIMARY KEY,
    item_id INTEGER NOT NULL REFERENCES items (id),
    name    TEXT NOT NULL,
    CONSTRAINT labels_name_not_empty CHECK (name <> '')
);
"#,
    include_str!("enum_fixture/sqlite.sql"),
    include_str!("set_fixture/sqlite.sql")
);

fn at(secs: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(secs, 0).expect("valid timestamp")
}

/// The seed rows every `Item` case starts from.
pub fn items() -> Vec<Item> {
    let meta = |score, flag, tags: &[&str], nested: Option<&str>| Meta {
        score,
        flag,
        tags: tags.iter().map(|t| t.to_string()).collect(),
        nested: nested.map(|k| Nested { k: k.into() }),
        note: None,
    };
    vec![
        Item {
            id: 1,
            name: "apple".into(),
            label: Some("red".into()),
            qty: 3,
            active: true,
            created_at: at(1_700_000_000),
            meta: meta(5, true, &["a", "b"], None),
            extra: None,
        },
        Item {
            id: 2,
            name: "banana".into(),
            label: None,
            qty: 12,
            active: false,
            created_at: at(1_700_000_100),
            meta: meta(7, false, &[], Some("v")),
            extra: Some(meta(1, true, &["x"], None)),
        },
        Item {
            id: 3,
            name: "cherry".into(),
            label: Some("dark_red".into()),
            qty: 7,
            active: true,
            created_at: at(1_700_000_200),
            meta: meta(9, true, &["c"], Some("w")),
            extra: None,
        },
        Item {
            id: 4,
            name: "date".into(),
            label: None,
            qty: 0,
            active: true,
            created_at: at(1_700_000_300),
            meta: meta(-1, false, &[], None),
            extra: None,
        },
    ]
}

/// The seed rows of the join cases: items 1 and 3 have reviews, 2 and 4 none.
pub fn reviews() -> Vec<Review> {
    let review = |id, item_id, stars, comment: Option<&str>| Review {
        id,
        item_id,
        stars,
        comment: comment.map(Into::into),
    };
    vec![
        review(10, 1, 5, Some("great")),
        review(11, 1, 2, None),
        review(12, 3, 4, Some("ok")),
    ]
}

/// The seed rows of the bounded value cases: multi-byte text, trailing and
/// embedded zero bytes, values at their limit and a missing salt.
pub fn tokens() -> Vec<Token> {
    let bytes = |b: &[u8]| VarBinary::new(b).expect("within the limit");

    vec![
        Token {
            id: 1,
            slug: VarChar::new("héllo-wörld").expect("within the limit"),
            digest: [0xde, 0xad, 0, 0],
            secret: bytes(&[0, 1, 2, 3, 4, 5, 6, 0]),
            salt: None,
        },
        Token {
            id: 2,
            slug: VarChar::new("sixteen-chars-ok").expect("within the limit"),
            digest: [1, 2, 3, 4],
            secret: bytes(&[9]),
            salt: Some(bytes(&[7, 0])),
        },
    ]
}

/// The seed rows of the decimal cases: negatives, zero and each column's
/// boundaries, written at fewer digits than the scale where they can be.
pub fn prices() -> Vec<Price> {
    let price = |id, amount: &str, wide: &str, ratio: Option<&str>| Price {
        id,
        amount: amount.parse().expect("fits NUMERIC(6,2)"),
        wide: wide.parse().expect("fits NUMERIC(18,4)"),
        ratio: ratio.map(|r| r.parse().expect("fits NUMERIC(5,5)")),
    };
    vec![
        price(1, "1.5", "99999999999999.9999", Some("0.12345")),
        price(2, "-9999.99", "-99999999999999.9999", None),
        price(3, "9999.99", "0", Some("-0.99999")),
        price(4, "0.01", "1.0001", Some("0")),
        price(5, "-0.01", "-1", Some("0.99999")),
    ]
}
