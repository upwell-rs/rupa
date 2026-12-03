//! Offset pages.
//!
//! The items are apple (1), banana (2), cherry (3) and date (4).

use super::*;

#[query(order_by = id, page = $page)]
fn items_page(page: Page) -> Vec<Item>;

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
