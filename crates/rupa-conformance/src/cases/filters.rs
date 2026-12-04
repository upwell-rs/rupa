//! `#[derive(Filter)]`: optional fields, empty lists and join filters.
//!
//! The items are apple (1, labelled, qty 3), banana (2, no label, qty 12,
//! inactive), cherry (3, labelled, qty 7) and date (4, no label, qty 0).

use super::*;

/// Every operator kind a filter field can take, over [`Item`].
#[derive(Debug, Default, Filter)]
#[filter(entity = Item)]
pub struct ItemFilter {
    #[filter(like = name)]
    pub name: Option<String>,
    #[filter(ilike = name)]
    pub name_ci: Option<String>,
    #[filter(gte = Item::qty)]
    pub min_qty: Option<i32>,
    #[filter(eq = active)]
    pub active: Option<bool>,
    #[filter(is_in = id)]
    pub ids: Option<Vec<i64>>,
    #[filter(is_in = name, empty = match_none)]
    pub names: Option<Vec<String>>,
    #[filter(is_null = label)]
    pub unlabelled: Option<bool>,
}

/// A filter over an item and its reviews: it needs `Review` joined.
#[derive(Debug, Default, Filter)]
#[filter(entity = Item)]
pub struct ReviewedFilter {
    #[filter(gte = Review::stars)]
    pub min_stars: Option<i32>,
    #[filter(flatten)]
    pub item: ItemFilter,
}

#[query(filter = $filter && active == true, order_by = id)]
fn active_matching(filter: &ItemFilter) -> Vec<Item>;

async fn matching<E: Executor>(e: &E, filter: ItemFilter) -> Vec<i64> {
    let rows = select::<Item>()
        .filter(&filter)
        .order_by(Item::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("select");

    rows.into_iter().map(|i| i.id).collect()
}

/// Unset fields add nothing, set ones are ANDed, and an empty `is_in` list
/// is absent unless the field says `empty = match_none`.
pub async fn case_filter_struct_fields<E: Executor>(e: &E) {
    seed(e).await;

    let cases = [
        (ItemFilter::default(), vec![1, 2, 3, 4]),
        (
            ItemFilter {
                min_qty: Some(3),
                active: Some(true),
                ..ItemFilter::default()
            },
            vec![1, 3],
        ),
        (
            ItemFilter {
                name: Some("%a%".into()),
                ..ItemFilter::default()
            },
            vec![1, 2, 4],
        ),
        (
            ItemFilter {
                name_ci: Some("%APP%".into()),
                ..ItemFilter::default()
            },
            vec![1],
        ),
        (
            ItemFilter {
                unlabelled: Some(true),
                ..ItemFilter::default()
            },
            vec![2, 4],
        ),
        (
            ItemFilter {
                unlabelled: Some(false),
                ..ItemFilter::default()
            },
            vec![1, 3],
        ),
        (
            ItemFilter {
                ids: Some(vec![2, 3, 9]),
                ..ItemFilter::default()
            },
            vec![2, 3],
        ),
        (
            ItemFilter {
                ids: Some(Vec::new()),
                ..ItemFilter::default()
            },
            vec![1, 2, 3, 4],
        ),
        (
            ItemFilter {
                names: Some(Vec::new()),
                ..ItemFilter::default()
            },
            Vec::new(),
        ),
        (
            ItemFilter {
                names: Some(vec!["date".into(), "fig".into()]),
                ..ItemFilter::default()
            },
            vec![4],
        ),
    ];

    for (filter, expected) in cases {
        let description = format!("{filter:?}");

        assert_eq!(matching(e, filter).await, expected, "{description}");
    }

    let unset = active_matching(&ItemFilter::default())
        .execute(e)
        .await
        .expect("query");
    let set = active_matching(&ItemFilter {
        unlabelled: Some(true),
        ..ItemFilter::default()
    })
    .execute(e)
    .await
    .expect("query");

    assert_eq!(unset.iter().map(|i| i.id).collect::<Vec<_>>(), [1, 3, 4]);
    assert_eq!(set.iter().map(|i| i.id).collect::<Vec<_>>(), [4]);
}

/// A filter with a field of a joined entity reads it from the join, and
/// its flattened item filter reads the item's columns from theirs.
pub async fn case_filter_struct_over_a_join<E: Executor>(e: &E) {
    crate::joins::seed(e).await;

    let reviewed = |filter: ReviewedFilter| async move {
        select::<Item>()
            .inner_join_on::<Review>(rupa::on!(Review::item_id == Item::id))
            .filter_by(&filter)
            .order_by(|(_, r)| r.col(Review::ID).asc())
            .all()
            .execute(e)
            .await
            .expect("join")
            .into_iter()
            .map(|(i, r)| (i.id, r.id))
            .collect::<Vec<_>>()
    };

    assert_eq!(
        reviewed(ReviewedFilter::default()).await,
        [(1, 10), (1, 11), (3, 12)]
    );
    assert_eq!(
        reviewed(ReviewedFilter {
            min_stars: Some(3),
            ..ReviewedFilter::default()
        })
        .await,
        [(1, 10), (3, 12)]
    );
    assert_eq!(
        reviewed(ReviewedFilter {
            min_stars: Some(3),
            item: ItemFilter {
                min_qty: Some(5),
                ..ItemFilter::default()
            },
        })
        .await,
        [(3, 12)]
    );
}
