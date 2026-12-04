//! Offset pages: rendered SQL, and execution on the memory backend.

use std::fmt::Write as _;

use rupa::Postgres;
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "posts", insert)]
pub struct Post {
    #[id]
    id: i64,
    score: i32,
    topic: Option<String>,
}

#[query(order_by = id, page = $page)]
fn paged(page: Page) -> Vec<Post>;

fn pg<R>(q: &Query<R>) -> String {
    let r = rupa::sql::render_query(q, &Postgres).expect("render");
    let mut out = r.sql;

    for (i, p) in r.params.iter().enumerate() {
        let _ = write!(out, "\n${} = {p:?}", i + 1);
    }

    out
}

fn posts() -> Vec<Post> {
    let post = |id, score, topic: Option<&str>| Post {
        id,
        score,
        topic: topic.map(Into::into),
    };

    vec![
        post(1, 3, Some("b")),
        post(2, 1, None),
        post(3, 3, Some("a")),
        post(4, 2, Some("b")),
        post(5, 3, None),
        post(6, 1, Some("a")),
        post(7, 2, Some("c")),
    ]
}

fn seeded() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Post>();
    insert::<Post>()
        .values(&posts())
        .affected()
        .execute(&db)
        .expect("seed");

    db
}

#[test]
fn offset_pages_run_on_memory() {
    let db = seeded();
    let ids = |page| -> Vec<i64> {
        paged(page)
            .execute(&db)
            .expect("a page")
            .iter()
            .map(|p| p.id)
            .collect()
    };

    assert_eq!(ids(Page::first(3)), [1, 2, 3]);
    assert_eq!(ids(Page::first(3).next()), [4, 5, 6]);
    assert_eq!(ids(Page::number(3, 3)), [7]);
    assert_eq!(ids(Page::new(3, 9)), Vec::<i64>::new());
}

#[test]
fn builders_page() {
    let db = seeded();
    let ids = select::<Post>()
        .filter(Post::SCORE.gt(1))
        .order_by(Post::ID.asc())
        .page(Page::number(2, 2))
        .all()
        .execute(&db)
        .expect("a page");

    assert_eq!(ids.iter().map(|p| p.id).collect::<Vec<_>>(), [4, 5]);
}

#[test]
fn rendered_sql() {
    let all = [pg(&paged(Page::number(2, 20)))];

    insta::assert_snapshot!(all.join("\n---\n"));
}
