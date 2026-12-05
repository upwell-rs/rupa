use rupa::Filter;
use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "t", insert)]
struct User { #[id] id: i64, email: String, score: i32 }
#[derive(Insertable)]
#[insertable(entity = User)]
struct NewUser<E> { id: i64, email: E, score: i32 }
#[derive(Updatable)]
#[updatable(entity = User)]
struct Rescore<S> { #[id] id: i64, score: Option<S> }
#[derive(Filter)]
#[filter(entity = User)]
struct ByScore<S> { #[filter(eq = score)] score: S }
fn insert<V: Insertable<User>>(_: &V) {}
fn update<V: Updatable<User>>(_: &V) {}
fn main() {
    insert(&NewUser { id: 1, email: 5_i32, score: 1 });
    update(&Rescore { id: 1, score: Some("high") });
    let _ = ByScore { score: "high" }.condition();
}
