//! Offset pages and keyset cursor pages: rendered SQL, and execution on
//! the memory backend.

use std::fmt::Write as _;

use rupa::prelude::*;
use rupa::{CursorError, ExecError as _, Postgres};
use rupa_driver_memory::MemoryDb;

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "posts", insert)]
pub struct Post {
    #[id]
    id: i64,
    score: i32,
    topic: Option<String>,
}

/// A comment on a [`Post`], for cursors over joins and groups.
#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "comments", insert)]
pub struct Comment {
    #[id]
    id: i64,
    #[column(references = Post)]
    post_id: i64,
    likes: i32,
}

/// Comments per post.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Post, left_join = Comment)]
pub struct CommentsPerPost {
    #[group_by(id)]
    post: i64,
    #[count(Comment::id)]
    comments: i64,
}

/// A post's score and a comment's likes, merged: neither key the pages
/// sort by is one of its fields.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Post, left_join = Comment)]
pub struct ScoreAndLikes {
    score: i32,
    #[from(Comment::likes)]
    likes: Option<i32>,
}

#[query(order_by = id, page = $page)]
fn paged(page: Page) -> Vec<Post>;

#[query(
    entity = Post,
    left_join = Comment,
    order_by = Comment::likes desc,
    order_by = Post::id,
    order_by = Comment::id,
    after = $after,
    limit = 2
)]
fn by_likes(after: Option<&Cursor>) -> CursorPage<(Post, Option<Comment>)>;

#[query(
    having = comments > 0,
    order_by = comments desc,
    order_by = post,
    after = $after,
    limit = 1
)]
fn busiest(after: Option<&Cursor>) -> CursorPage<CommentsPerPost>;

#[query(order_by = Post::id desc, order_by = Comment::id, after = $after, limit = 2)]
fn merged(after: Option<&Cursor>) -> CursorPage<ScoreAndLikes>;

/// Sorted by an aggregate alone, which misses the grouping key.
#[query(order_by = comments desc, after = $after, limit = 1)]
fn by_comments(after: Option<&Cursor>) -> CursorPage<CommentsPerPost>;

#[query(order_by = id, after = $after, limit = $n)]
fn by_id(after: Option<&Cursor>, n: u64) -> CursorPage<Post>;

#[query(order_by = score desc, order_by = id desc, after = $after, limit = 3)]
fn by_score(after: Option<&Cursor>) -> CursorPage<Post>;

#[query(order_by = score desc, order_by = id, after = $after, limit = 3)]
fn by_score_mixed(after: Option<&Cursor>) -> CursorPage<Post>;

#[query(order_by = topic, order_by = id, after = $after, limit = 2)]
fn by_topic(after: Option<&Cursor>) -> CursorPage<Post>;

#[query(order_by = topic desc, order_by = id, after = $after, limit = 2)]
fn by_topic_desc(after: Option<&Cursor>) -> CursorPage<Post>;

#[query(filter = score > 1, order_by = id, limit = 2)]
fn first_page() -> CursorPage<Post>;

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

/// A cursor page query, given the cursor it starts after.
type PageQuery = dyn Fn(Option<&Cursor>) -> Query<CursorPage<Post>>;

/// The ids of every page, following each page's cursor to the next.
fn walk(
    db: &MemoryDb,
    query: impl Fn(Option<&Cursor>) -> Query<CursorPage<Post>>,
) -> Vec<Vec<i64>> {
    let mut pages = Vec::new();
    let mut cursor = None;

    loop {
        let page = query(cursor.as_ref()).execute(db).expect("a page");

        pages.push(page.items.iter().map(|p| p.id).collect());

        match page.next {
            Some(next) => cursor = Some(next),
            None => return pages,
        }
    }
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
fn cursor_pages_run_on_memory() {
    let db = seeded();
    let cases: [(&str, Vec<Vec<i64>>, &PageQuery); 5] = [
        ("by id", vec![vec![1, 2, 3], vec![4, 5, 6], vec![7]], &|c| {
            by_id(c, 3)
        }),
        (
            "by score, id desc",
            vec![vec![5, 3, 1], vec![7, 4, 6], vec![2]],
            &by_score,
        ),
        (
            "by score desc, id",
            vec![vec![1, 3, 5], vec![4, 7, 2], vec![6]],
            &by_score_mixed,
        ),
        (
            "by topic, nulls last",
            vec![vec![3, 6], vec![1, 4], vec![7, 2], vec![5]],
            &by_topic,
        ),
        (
            "by topic desc, nulls first",
            vec![vec![2, 5], vec![7, 1], vec![4, 3], vec![6]],
            &by_topic_desc,
        ),
    ];

    for (name, expected, query) in cases {
        assert_eq!(walk(&db, query), expected, "{name}");
    }

    assert_eq!(walk(&db, |c| by_id(c, 7)), [vec![1, 2, 3, 4, 5, 6, 7]]);
}

#[test]
fn a_page_ends_where_the_rows_do() {
    let db = seeded();
    let first = first_page().execute(&db).expect("first page");

    assert_eq!(first.items.iter().map(|p| p.id).collect::<Vec<_>>(), [1, 3]);
    assert!(first.next.is_some());
}

/// A model's sort keys are checked by its select: groups sorted without
/// every grouping key are refused before the query runs.
#[test]
fn groups_without_their_key_are_refused() {
    let db = seeded();
    let refused = by_comments(None).execute(&db).expect_err("no grouping key");

    assert!(
        matches!(
            refused.result_error(),
            Some(rupa::core::ResultError::Cursor(CursorError::NotUnique))
        ),
        "{refused:?}"
    );
}

#[test]
fn foreign_and_altered_cursors_are_refused() {
    let db = seeded();
    let by_id_next = by_id(None, 2)
        .execute(&db)
        .expect("a page")
        .next
        .expect("more");
    let refused = by_score(Some(&by_id_next))
        .execute(&db)
        .expect_err("another order");
    let mut altered = by_id_next.as_str().to_owned().into_bytes();

    altered[3] ^= 1;

    assert!(
        matches!(
            refused.result_error(),
            Some(rupa::core::ResultError::Cursor(CursorError::OtherQuery))
        ),
        "{refused:?}"
    );
    assert_eq!(
        String::from_utf8(altered).expect("ascii").parse::<Cursor>(),
        Err(CursorError::Malformed)
    );
}

#[test]
fn builders_page_and_cursor() {
    let db = seeded();
    let next = by_id(None, 2)
        .execute(&db)
        .expect("a page")
        .next
        .expect("more");
    let not_unique = select::<Post>()
        .order_by(Post::SCORE.asc())
        .limit(2)
        .cursor_page()
        .execute(&db)
        .expect_err("score alone ties");
    let built = select::<Post>()
        .filter(Post::SCORE.gt(1))
        .order_by(Post::ID.asc())
        .after(&next)
        .limit(2)
        .cursor_page();

    assert!(
        matches!(
            not_unique.result_error(),
            Some(rupa::core::ResultError::Cursor(CursorError::NotUnique))
        ),
        "{not_unique:?}"
    );
    assert_eq!(
        built
            .execute(&db)
            .expect("a page")
            .items
            .iter()
            .map(|p| p.id)
            .collect::<Vec<_>>(),
        [3, 4]
    );
}

#[test]
fn rendered_sql() {
    let db = seeded();
    let next = |query: Query<CursorPage<Post>>| query.execute(&db).expect("a page").next;
    let after_id = next(by_id(None, 3));
    let after_score = next(by_score(None));
    let after_mixed = next(by_score_mixed(None));
    let after_topic = next(by_topic(None));
    let after_null =
        next(by_topic(next(by_topic(None)).as_ref())).and_then(|c| next(by_topic(Some(&c))));
    let after_topic_desc = next(by_topic_desc(None));
    let all = [
        pg(&paged(Page::number(2, 20))),
        pg(&by_id(None, 3)),
        pg(&by_id(after_id.as_ref(), 3)),
        pg(&by_score(after_score.as_ref())),
        pg(&by_score_mixed(after_mixed.as_ref())),
        pg(&by_topic(after_topic.as_ref())),
        pg(&by_topic(after_null.as_ref())),
        pg(&by_topic_desc(after_topic_desc.as_ref())),
        pg(&select::<Post>().order_by(Post::SCORE.asc()).cursor_page()),
    ];

    insta::assert_snapshot!(all.join("\n---\n"));
}

#[test]
fn rendered_sql_over_joins_and_groups() {
    let mut db = seeded();

    db.register::<Comment>();
    insert::<Comment>()
        .values(&[
            Comment {
                id: 1,
                post_id: 1,
                likes: 4,
            },
            Comment {
                id: 2,
                post_id: 1,
                likes: 1,
            },
            Comment {
                id: 3,
                post_id: 3,
                likes: 4,
            },
        ])
        .affected()
        .execute(&db)
        .expect("seed comments");

    let after_likes = by_likes(None).execute(&db).expect("a page");
    let after_busiest = busiest(None).execute(&db).expect("a page");
    let after_merged = merged(None).execute(&db).expect("a page");
    let all = [
        pg(&by_likes(after_likes.next.as_ref())),
        pg(&busiest(after_busiest.next.as_ref())),
        pg(&merged(after_merged.next.as_ref())),
    ];

    assert_eq!(
        after_busiest.items,
        [CommentsPerPost {
            post: 1,
            comments: 2
        }]
    );
    assert_eq!(
        after_merged.items,
        [
            ScoreAndLikes {
                score: 2,
                likes: None
            },
            ScoreAndLikes {
                score: 1,
                likes: None
            }
        ]
    );
    insta::assert_snapshot!(all.join("\n---\n"));
}
