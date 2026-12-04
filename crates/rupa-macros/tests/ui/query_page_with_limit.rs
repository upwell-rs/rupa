use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "posts")]
pub struct Post { #[id] id: i64 }

#[query(order_by = id, page = $page, limit = 10)]
fn paged(page: Page) -> Vec<Post>;

#[query(order_by = id, page = 2)]
fn literal() -> Vec<Post>;

fn main() {}
