//! Offset pages, offset pages with their total, and keyset cursor pages.
//!
//! The items are apple (1, "red", qty 3), banana (2, no label, qty 12,
//! inactive), cherry (3, "dark_red", qty 7) and date (4, no label, qty 0).
//! Every backend orders NULLs last ascending and first descending, so a
//! cursor walks the same pages everywhere.

use rupa::CursorError;

use super::*;

#[query(order_by = id, page = $page)]
fn items_page(page: Page) -> Vec<Item>;

#[query(filter = qty > 0, order_by = id, page = $page)]
fn stocked(page: Page) -> Paged<Item>;

#[query(filter = qty > 0, order_by = id, offset = $skip)]
fn stocked_from(skip: u64) -> Paged<Item>;

/// Items per label; the unlabelled items make one group.
#[derive(Debug, PartialEq, rupa::Aggregate)]
pub struct ItemsPerLabel {
    #[group_by(Item::LABEL)]
    label: Option<String>,
    #[count]
    items: i64,
}

#[query(entity = Item, aggregate, order_by = label, page = $page)]
fn labels(page: Page) -> Paged<ItemsPerLabel>;

#[query(entity = Item, having = items > 1 || max(Item::qty) > $qty, order_by = label, page = $page)]
fn crowded_or_stocked_labels(qty: i32, page: Page) -> Paged<ItemsPerLabel>;

#[query(order_by = id, after = $after, limit = 2)]
fn by_id(after: Option<&Cursor>) -> CursorPage<Item>;

#[query(order_by = qty desc, order_by = id desc, after = $after, limit = 1)]
fn by_qty_desc(after: Option<&Cursor>) -> CursorPage<Item>;

#[query(order_by = active desc, order_by = id, after = $after, limit = 1)]
fn active_first(after: Option<&Cursor>) -> CursorPage<Item>;

#[query(order_by = label, order_by = id, after = $after, limit = 1)]
fn by_label(after: Option<&Cursor>) -> CursorPage<Item>;

#[query(order_by = label desc, order_by = id, after = $after, limit = 1)]
fn by_label_desc(after: Option<&Cursor>) -> CursorPage<Item>;

/// The ids of each page `query` returns, following every page's cursor.
async fn walk<E, Q>(e: &E, query: Q) -> Vec<Vec<i64>>
where
    E: Executor,
    Q: Fn(Option<&Cursor>) -> Query<CursorPage<Item>>,
{
    let mut pages = Vec::new();
    let mut cursor = None;

    loop {
        let page = query(cursor.as_ref()).execute(e).await.expect("a page");

        pages.push(page.items.iter().map(|i| i.id).collect());

        match page.next {
            Some(next) => cursor = Some(next),
            None => return pages,
        }
    }
}

/// `page = $p` is a `LIMIT` and an `OFFSET`; a page past the end is empty.
pub async fn case_offset_pages<E: Executor>(e: &E) {
    seed(e).await;

    let cases = [
        (Page::first(3), vec![1, 2, 3]),
        (Page::first(3).next(), vec![4]),
        (Page::number(2, 2), vec![3, 4]),
        (Page::new(2, 10), vec![]),
    ];

    for (page, expected) in cases {
        let rows = items_page(page).execute(e).await.expect("a page");

        assert_eq!(
            rows.into_iter().map(|i| i.id).collect::<Vec<_>>(),
            expected,
            "{page:?}"
        );
    }
}

/// A `Paged` page carries the total of every page: read from `COUNT(*)
/// OVER ()` on a full and on a last, partial page, and counted by a second
/// statement on a page past the end, which has no row to carry it.
pub async fn case_paged_totals<E: Executor>(e: &E) {
    seed(e).await;

    let cases = [
        (Page::first(2), vec![1, 2]),
        (Page::number(2, 2), vec![3]),
        (Page::new(2, 10), vec![]),
    ];

    for (page, expected) in cases {
        let paged = stocked(page).execute(e).await.expect("a page");

        assert_eq!(
            paged.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            expected,
            "{page:?}"
        );
        assert_eq!(paged.total, 3, "{page:?}");
        assert_eq!(paged.page, page);
    }

    let joined = select::<Item>()
        .inner_join_on::<Item>(|(a, b)| b.col(Item::ID).eq(a.col(Item::ID)))
        .order_by(|(a, _)| a.col(Item::ID).asc())
        .page(Page::new(3, 3))
        .paged()
        .execute(e)
        .await
        .expect("a joined page");

    assert_eq!(joined.items.len(), 1);
    assert_eq!(joined.total, 4);
}

/// Without a limit, a `Paged` page is every row from its offset on, and
/// its total still comes from the window.
pub async fn case_paged_without_a_limit<E: Executor>(e: &E) {
    seed(e).await;

    let cases = [(0, vec![1, 2, 3]), (1, vec![2, 3]), (5, vec![])];

    for (skip, expected) in cases {
        let paged = stocked_from(skip).execute(e).await.expect("a page");

        assert_eq!(
            paged.items.iter().map(|i| i.id).collect::<Vec<_>>(),
            expected,
            "{skip}"
        );
        assert_eq!(paged.total, 3, "{skip}");
        assert_eq!(paged.page, Page::new(u64::MAX, skip));
        assert!(!paged.has_next());
    }
}

/// A grouped query pages its groups, and `COUNT(*) OVER ()` counts groups
/// because windows run after `GROUP BY` and `HAVING`; a page past the end
/// counts them with a second statement. Labels sort `dark_red`, `red`,
/// then the unlabelled group.
pub async fn case_paged_groups<E: Executor>(e: &E) {
    seed(e).await;

    let labelled = |paged: &Paged<ItemsPerLabel>| {
        paged
            .items
            .iter()
            .map(|g| (g.label.clone(), g.items))
            .collect::<Vec<_>>()
    };
    let label = |l: &str| Some(l.to_owned());
    let cases = [
        (
            Page::first(2),
            vec![(label("dark_red"), 1), (label("red"), 1)],
        ),
        (Page::new(2, 2), vec![(None, 2)]),
        (Page::new(2, 10), vec![]),
    ];

    for (page, expected) in cases {
        let declared = labels(page).execute(e).await.expect("a page");
        let built = select::<Item>()
            .aggregate::<ItemsPerLabel>()
            .order_by(ItemsPerLabel::LABEL.asc())
            .page(page)
            .paged()
            .execute(e)
            .await
            .expect("a page");

        assert_eq!(labelled(&declared), expected, "{page:?}");
        assert_eq!(declared.total, 3, "{page:?}");
        assert_eq!(built, declared, "{page:?}");
    }

    let kept = crowded_or_stocked_labels(5, Page::first(1))
        .execute(e)
        .await
        .expect("a page");
    let past = crowded_or_stocked_labels(5, Page::new(1, 4))
        .execute(e)
        .await
        .expect("a page past the end");

    assert_eq!(labelled(&kept), [(label("dark_red"), 1)]);
    assert_eq!((kept.total, past.total), (2, 2));
    assert!(past.items.is_empty());
}

/// Cursors walk every row once, in order: ascending, descending, mixed
/// directions, and over a nullable key in both directions.
pub async fn case_cursor_pages<E: Executor>(e: &E) {
    seed(e).await;

    assert_eq!(walk(e, by_id).await, [vec![1, 2], vec![3, 4]]);
    assert_eq!(walk(e, by_qty_desc).await, [[2], [3], [1], [4]]);
    assert_eq!(walk(e, active_first).await, [[1], [3], [4], [2]]);
    assert_eq!(walk(e, by_label).await, [[3], [1], [2], [4]]);
    assert_eq!(walk(e, by_label_desc).await, [[2], [4], [1], [3]]);
}

/// A cursor of another query, or one altered in transit, is refused before
/// anything runs.
pub async fn case_foreign_and_altered_cursors_are_refused<E: Executor>(e: &E) {
    seed(e).await;

    let next = by_id(None)
        .execute(e)
        .await
        .expect("a page")
        .next
        .expect("more rows");
    let foreign = by_label(Some(&next))
        .execute(e)
        .await
        .expect_err("a cursor of another order");
    let mut altered = next.as_str().to_owned().into_bytes();

    altered[4] ^= 1;

    assert!(
        matches!(
            foreign.result_error(),
            Some(ResultError::Cursor(CursorError::OtherQuery))
        ),
        "{foreign:?}"
    );
    assert_eq!(
        String::from_utf8(altered).expect("ascii").parse::<Cursor>(),
        Err(CursorError::Malformed)
    );
}
