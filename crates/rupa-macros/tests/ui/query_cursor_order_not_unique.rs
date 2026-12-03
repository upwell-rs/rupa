use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "posts", unique_keys(slug))]
pub struct Post { #[id] id: i64, score: i32, slug: Option<String> }

#[query(order_by = score, after = $after, limit = 20)]
fn by_score(after: Option<&Cursor>) -> CursorPage<Post>;

#[query(order_by = slug, after = $after, limit = 20)]
fn by_slug(after: Option<&Cursor>) -> CursorPage<Post>;

#[query(order_by = score, order_by = id, after = $after, offset = 5)]
fn with_offset(after: Option<&Cursor>) -> CursorPage<Post>;

#[query(order_by = id, after = $after)]
fn not_a_page(after: Option<&Cursor>) -> Vec<Post>;

fn main() {}
