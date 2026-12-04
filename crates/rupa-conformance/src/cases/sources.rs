//! Statements that name a column of a table they do not read.

use rupa::SourceError;
use rupa::core::ir::{SourceId, TableRef};

use super::*;

/// Fails unless `result` is the refusal of `column` of `reviews`, used on
/// the first source of a statement reading `sources`.
fn assert_refused<T: Debug, Er: ExecError>(
    result: Result<T, Er>,
    column: &'static str,
    sources: &[TableRef],
) {
    let expected = SourceError::ForeignColumn {
        column,
        table: Review::TABLE,
        row_source: SourceId(0),
        sources: sources.into(),
    };
    let error = result.expect_err("a column of another table is refused");

    assert!(error.to_string().contains(&expected.to_string()), "{error}");
}

/// `items` and `reviews` both have an `id`. Before rupa checked sources,
/// `select::<Item>().filter(Review::ID.eq(2))` rendered `"id" = $1` against
/// `items`, so it returned item 2, and the update and delete wrote to it.
/// Every backend now refuses such a statement before running anything, and
/// a plain handle of a joined entity, which names the first source, too.
/// The compiler refuses them first; `.unscoped()` opts out of that, so the
/// run-time check is what stands here.
pub async fn case_a_column_of_another_table_is_refused<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let items_only = [Item::TABLE];
    let joined = [Item::TABLE, Review::TABLE];
    let selected = select::<Item>()
        .filter(Review::ID.eq(2).unscoped())
        .all()
        .execute(e)
        .await;
    let updated = update::<Item>()
        .set(Item::QTY, &0)
        .filter(Review::ID.eq(2).unscoped())
        .affected()
        .execute(e)
        .await;
    let deleted = delete::<Item>()
        .filter(Review::ID.eq(2).unscoped())
        .affected()
        .execute(e)
        .await;
    let plain_in_join = select::<Item>()
        .inner_join_on::<Review>(rupa::on!(Review::item_id == Item::id))
        .filter(|_| Review::ID.eq(2).unscoped())
        .all()
        .execute(e)
        .await;
    let through_source = select::<Item>()
        .inner_join_on::<Review>(rupa::on!(Review::item_id == Item::id))
        .filter(|(_, r)| r.col(Review::ID).eq(10))
        .all()
        .execute(e)
        .await
        .expect("a joined source's column");
    let left = select::<Item>()
        .order_by(Item::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("select");

    assert_refused(selected, "id", &items_only);
    assert_refused(updated, "id", &items_only);
    assert_refused(deleted, "id", &items_only);
    assert_refused(plain_in_join, "id", &joined);
    assert_eq!(
        through_source
            .iter()
            .map(|(i, r)| (i.id, r.id))
            .collect::<Vec<_>>(),
        [(1, 10)]
    );
    assert_eq!(
        left.iter().map(|i| (i.id, i.qty)).collect::<Vec<_>>(),
        items().iter().map(|i| (i.id, i.qty)).collect::<Vec<_>>(),
        "nothing was updated or deleted"
    );
}
