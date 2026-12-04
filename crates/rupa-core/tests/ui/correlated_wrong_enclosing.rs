#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::{Post, User};
use rupa_core::prelude::*;

fn main() {
    // A subquery correlated with users, used under a select of posts.
    let posts_of_user = select::<Post>().correlate(Post::USER_ID.eq(User::ID.outer()));
    let _ = select::<Post>().filter(exists(posts_of_user));

    // A correlated IN yields the tested type, as an uncorrelated one does.
    let titles = select::<Post>()
        .correlate(Post::USER_ID.eq(User::ID.outer()))
        .column(Post::TITLE);
    let _ = select::<User>().filter(User::ID.in_(titles));
}
