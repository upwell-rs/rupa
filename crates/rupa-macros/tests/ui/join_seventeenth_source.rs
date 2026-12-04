use rupa::prelude::*;
#[derive(Debug, Entity)]
#[entity(table = "items")]
pub struct Item { #[id] id: i64 }

fn main() {
    let _ = select::<Item>()
        .inner_join_on::<Item>(|(a, b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .inner_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .left_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .left_join_on::<Item>(|(a, .., b)| b.col(Item::ID).eq(a.col(Item::ID)));
}
