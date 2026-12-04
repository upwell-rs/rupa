use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "users")]
struct User {
    #[id]
    id: i64,
}

#[query(order_by = id)]
fn vec_without_batches() -> impl Iterator<Item = Vec<User>>;

#[query(order_by = id, batches = $n)]
fn batches_of_rows(n: std::num::NonZeroUsize) -> impl Iterator<Item = User>;

#[query(order_by = id, batches = 2)]
fn batches_of_fixed_batches() -> impl Iterator<Item = rupa::Batch<2, User>>;

#[query(order_by = id, batches = 0)]
fn zero_batches() -> impl Iterator<Item = Vec<User>>;

#[query(order_by = id, batches = $missing)]
fn unknown_batch_parameter() -> impl Iterator<Item = Vec<User>>;

#[query(order_by = id, batches = 2)]
fn buffered_batches() -> Vec<User>;

#[query(get)]
fn streamed_get(id: i64) -> impl Iterator<Item = User>;

fn main() {}
