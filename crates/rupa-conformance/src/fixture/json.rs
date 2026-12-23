//! Entities with JSON columns, typed and marked, and their documents.

use rupa::Json;
use rupa::prelude::*;
use serde::{Deserialize, Serialize};

/// The document of the JSON columns.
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

/// An object inside [`Meta`].
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Nested {
    pub k: String,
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
