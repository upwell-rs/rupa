use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "t")]
struct User { #[id] id: i64, email: String }
#[derive(Insertable)]
#[insertable(entity = User)]
struct NewUser<'a, E> { id: &'a i64, email: E }
#[derive(Updatable)]
#[updatable(entity = User)]
struct Rename<const N: usize> { #[id] id: i64, email: Option<String> }
#[derive(Filter)]
#[filter(entity = User)]
struct ByEmail<E> { #[filter(eq = email)] email: E }
fn main() {}
