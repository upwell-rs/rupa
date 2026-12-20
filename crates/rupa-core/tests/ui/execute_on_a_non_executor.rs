//! `execute` on a value that is no executor names the query and the executors it runs on.

use rupa_core::exec::Execute as _;
use rupa_core::{Query, raw};

fn update() -> Query<u64> {
    raw().sql("UPDATE notes SET pinned = TRUE").affected()
}

fn main() {
    let _ = update().execute(&5i32);
}
