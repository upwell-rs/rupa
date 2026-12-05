use rupa::prelude::*;
#[derive(Entity)]
#[entity(table = "t", update)]
struct Entry { #[id] stack: String, #[id] key: String, value: String }

#[derive(Updatable)]
#[updatable(entity = Entry)]
struct Swapped { #[id] key: String, #[id] stack: String, value: Option<String> }

#[derive(Updatable)]
#[updatable(entity = Entry)]
struct Partial { #[id] stack: String, value: Option<String> }
fn main() {}
