//! `Paged<T>`, a page and its total: rendered SQL, and execution on the
//! memory backend, past the end, of groups and without a limit included.

use std::fmt::Write as _;

use rupa::core::exec::{Outcome, Step};
use rupa::core::row::ValueRows;
use rupa::prelude::*;
use rupa::{ExecError as _, PagedError, Postgres, ResultError};
use rupa_driver_memory::MemoryDb;

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "posts", insert)]
pub struct Post {
    #[id]
    id: i64,
    score: i32,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "votes", insert)]
pub struct Vote {
    #[id]
    id: i64,
    post_id: i64,
}

#[query(filter = score > 1, order_by = id, page = $page)]
fn scored(page: Page) -> Paged<Post>;

#[query(order_by = id, limit = $n, offset = $skip)]
fn window(n: u64, skip: u64) -> Paged<Post>;

#[query(
    inner_join = Vote on Vote::post_id == Post::id,
    filter = Post::score > 1,
    order_by = Vote::id,
    page = $page
)]
fn votes(page: Page) -> Paged<(Post, Vote)>;

#[query(order_by = id, offset = $skip)]
fn from_offset(skip: u64) -> Paged<Post>;

/// Votes per post.
#[derive(Debug, Clone, PartialEq, Aggregate)]
struct VotesPerPost {
    #[group_by(Vote::POST_ID)]
    post_id: i64,
    #[count]
    votes: i64,
}

#[query(entity = Vote, aggregate, order_by = post_id, page = $page)]
fn votes_per_post(page: Page) -> Paged<VotesPerPost>;

#[query(entity = Vote, having = votes > 1, order_by = post_id, page = $page)]
fn busy_posts(page: Page) -> Paged<VotesPerPost>;

fn pg<R>(q: &Query<R>) -> String {
    let r = rupa::sql::render_query(q, &Postgres).expect("render");
    let mut out = r.sql;

    for (i, p) in r.params.iter().enumerate() {
        let _ = write!(out, "\n${} = {p:?}", i + 1);
    }

    out
}

/// Posts 1 to 7; those with a score over 1 are 1, 3, 4, 5 and 7. Posts 1
/// and 3 have two votes each, post 4 one.
fn seeded() -> MemoryDb {
    let mut db = MemoryDb::new();
    let posts = [(1, 3), (2, 1), (3, 3), (4, 2), (5, 3), (6, 1), (7, 2)]
        .map(|(id, score)| Post { id, score });
    let votes =
        [(1, 1), (2, 3), (3, 1), (4, 4), (5, 3), (6, 2)].map(|(id, post_id)| Vote { id, post_id });

    db.register::<Post>();
    db.register::<Vote>();
    insert::<Post>()
        .values(&posts)
        .affected()
        .execute(&db)
        .expect("posts");
    insert::<Vote>()
        .values(&votes)
        .affected()
        .execute(&db)
        .expect("votes");

    db
}

/// The ids and the total of a page.
fn ids<T>(page: &Paged<T>, id: impl Fn(&T) -> i64) -> (Vec<i64>, i64) {
    (page.items.iter().map(id).collect(), page.total)
}

#[test]
fn a_page_carries_the_total_of_every_page() {
    let db = seeded();
    let cases = [
        (Page::first(2), vec![1, 3], 5),
        (Page::number(2, 2), vec![4, 5], 5),
        (Page::number(3, 2), vec![7], 5),
        (Page::new(2, 10), vec![], 5),
        (Page::first(0), vec![], 5),
    ];

    for (page, items, total) in cases {
        let paged = scored(page).execute(&db).expect("a page");

        assert_eq!(ids(&paged, |p| p.id), (items, total), "{page:?}");
        assert_eq!(paged.page, page);
    }
}

#[test]
fn a_page_of_no_rows_counts_zero() {
    let mut db = MemoryDb::new();

    db.register::<Post>();

    let first = scored(Page::first(2)).execute(&db).expect("a page");
    let later = scored(Page::number(3, 2)).execute(&db).expect("a page");

    assert_eq!(ids(&first, |p| p.id), (vec![], 0));
    assert_eq!(ids(&later, |p| p.id), (vec![], 0));
}

#[test]
fn limit_and_offset_make_a_page_too() {
    let db = seeded();
    let paged = window(3, 5).execute(&db).expect("a page");

    assert_eq!(ids(&paged, |p| p.id), (vec![6, 7], 7));
    assert_eq!(paged.page, Page::new(3, 5));
    assert!(!paged.has_next());
}

#[test]
fn joined_rows_page_with_their_total() {
    let db = seeded();
    let vote_ids = |page| ids(&votes(page).execute(&db).expect("a page"), |(_, v)| v.id);

    assert_eq!(vote_ids(Page::first(2)), (vec![1, 2], 5));
    assert_eq!(vote_ids(Page::number(3, 2)), (vec![5], 5));
    assert_eq!(vote_ids(Page::new(2, 6)), (vec![], 5));
}

#[test]
fn builders_page_with_a_total() {
    let db = seeded();
    let built = |page| {
        select::<Post>()
            .filter(Post::SCORE.gt(1))
            .order_by(Post::ID.asc())
            .page(page)
            .paged()
            .execute(&db)
            .expect("a page")
    };
    let joined = select::<Post>()
        .inner_join_on::<Vote>(|(post, vote)| vote.col(Vote::POST_ID).eq(post.col(Post::ID)))
        .filter(|(post, _)| post.col(Post::SCORE).gt(2))
        .order_by(|(_, vote)| vote.col(Vote::ID).asc())
        .page(Page::new(2, 1))
        .paged()
        .execute(&db)
        .expect("a page");

    assert_eq!(ids(&built(Page::number(2, 2)), |p| p.id), (vec![4, 5], 5));
    assert_eq!(ids(&built(Page::new(2, 9)), |p| p.id), (vec![], 5));
    assert_eq!(ids(&joined, |(_, v)| v.id), (vec![2, 3], 4));
}

#[test]
fn a_page_without_a_limit_has_every_row_from_its_offset() {
    let db = seeded();
    let built = select::<Post>()
        .filter(Post::SCORE.gt(1))
        .order_by(Post::ID.asc())
        .paged()
        .execute(&db)
        .expect("a page");
    let cases = [(0, vec![1, 2, 3, 4, 5, 6, 7]), (5, vec![6, 7]), (9, vec![])];

    for (skip, items) in cases {
        let paged = from_offset(skip).execute(&db).expect("a page");

        assert_eq!(ids(&paged, |p| p.id), (items, 7), "{skip}");
        assert_eq!(paged.page, Page::new(u64::MAX, skip));
        assert!(!paged.has_next());
    }

    assert_eq!(ids(&built, |p| p.id), (vec![1, 3, 4, 5, 7], 5));
}

#[test]
fn grouped_queries_page_their_groups() {
    let db = seeded();
    let post_ids = |paged: Paged<VotesPerPost>| ids(&paged, |v| v.post_id);
    let cases = [
        (Page::first(3), vec![1, 2, 3]),
        (Page::number(2, 3), vec![4]),
        (Page::new(2, 10), vec![]),
    ];

    for (page, items) in cases {
        let declared = votes_per_post(page).execute(&db).expect("a page");
        let built = select::<Vote>()
            .aggregate::<VotesPerPost>()
            .order_by(VotesPerPost::POST_ID.asc())
            .page(page)
            .paged()
            .execute(&db)
            .expect("a page");

        assert_eq!(declared.page, page);
        assert_eq!(post_ids(declared), (items.clone(), 4), "{page:?}");
        assert_eq!(post_ids(built), (items, 4), "{page:?}");
    }

    assert_eq!(
        post_ids(busy_posts(Page::first(1)).execute(&db).expect("a page")),
        (vec![1], 2)
    );
    assert_eq!(
        post_ids(busy_posts(Page::new(1, 5)).execute(&db).expect("a page")),
        (vec![], 2)
    );
}

#[test]
fn grouped_counts_count_groups() {
    let db = seeded();
    let keyed = select::<Vote>().group_by(Vote::POST_ID).count();
    let having = select::<Vote>()
        .group_by(Vote::POST_ID)
        .having(count_all().gt(1))
        .order_by(Vote::POST_ID.asc())
        .limit(1)
        .count();
    let aggregated = select::<Vote>()
        .aggregate::<VotesPerPost>()
        .having(VotesPerPost::VOTES.gt(1))
        .count();
    let one_group = select::<Vote>().having(count_all().gt(1)).count();

    assert_eq!(keyed.execute(&db).expect("groups"), 4);
    assert_eq!(having.execute(&db).expect("groups"), 2);
    assert_eq!(aggregated.execute(&db).expect("groups"), 2);
    assert_eq!(one_group.execute(&db).expect("groups"), 1);
}

#[test]
fn builders_refuse_a_page_after_a_cursor() {
    let db = seeded();
    let cursor = select::<Post>()
        .order_by(Post::ID.asc())
        .limit(2)
        .cursor_page()
        .execute(&db)
        .expect("a cursor page")
        .next
        .expect("more");
    let error = select::<Post>()
        .order_by(Post::ID.asc())
        .after(&cursor)
        .limit(2)
        .paged()
        .execute(&db)
        .expect_err("refused");

    assert!(
        matches!(
            error.result_error(),
            Some(ResultError::Paged(PagedError::AfterCursor))
        ),
        "{error:?}"
    );
}

#[test]
fn rendered_sql() {
    let past_the_end = scored(Page::new(2, 10));
    let none = Outcome::Rows(Box::new(ValueRows::new(Vec::new())));
    let Step::Then(count) = past_the_end.finish(none).expect("decodes") else {
        panic!("a page past the end is counted");
    };
    let none = Outcome::Rows(Box::new(ValueRows::new(Vec::new())));
    let Step::Then(grouped_count) = busy_posts(Page::new(2, 10)).finish(none).expect("decodes")
    else {
        panic!("a page of groups past the end is counted");
    };
    let all = [
        pg(&scored(Page::number(2, 2))),
        pg(&window(3, 5)),
        pg(&votes(Page::first(2))),
        pg(count.query()),
        pg(&select::<Post>().order_by(Post::ID.asc()).paged()),
        pg(&from_offset(5)),
        pg(&busy_posts(Page::number(2, 2))),
        pg(grouped_count.query()),
    ];

    insta::assert_snapshot!(all.join("\n---\n"));
}
