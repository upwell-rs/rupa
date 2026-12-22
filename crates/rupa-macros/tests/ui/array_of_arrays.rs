//! An array column holds one dimension: a `Vec` of `Vec`s is no column
//! type, while a `Vec<Vec<u8>>` is an array of bytes.

use rupa::prelude::*;

/// A table with nested arrays.
#[derive(Entity)]
#[entity(table = "grids")]
struct Grid {
    #[id] id: i64,
    cells: Vec<Vec<i32>>,
    rows: Option<Vec<Vec<String>>>,
    blobs: Vec<Vec<u8>>,
}

fn main() {}
