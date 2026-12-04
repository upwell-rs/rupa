use rupa::prelude::*;
use rupa::VarChar;

#[derive(Debug, Entity)]
#[entity(table = "posts", update_columns)]
pub struct Post {
    #[id]
    id: i64,
    slug: VarChar<8>,
}

fn main() {
    let _ = Post::SLUG.eq("far too long for eight");
    let _ = update::<Post>().set_expr(Post::SLUG, "far too long for eight");
}
