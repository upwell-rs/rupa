//! Entities of byte columns, owned and shared.

use rupa::core::__deps::bytes::Bytes;
use rupa::prelude::*;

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
