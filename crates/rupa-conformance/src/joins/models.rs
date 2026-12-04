//! `#[derive(Model)]`: columns, global joins and joined fields read in one
//! `SELECT`, decoded the same on every backend.

use rupa::{Cursor, CursorError, CursorPage};

use super::*;

/// An item's id, name and label.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item)]
pub struct ItemBrief {
    id: i64,
    name: String,
    label: Option<String>,
}

/// An item with the name of its one label, joined inner: an item without
/// a label is no `LabelledItem`.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item, inner_join = Label)]
pub struct LabelledItem {
    id: i64,
    #[from(Label::name)]
    tag: String,
}

/// A review with its item, joined inner, and the item again as a
/// labelled item, joined left: `None` for an item without a label, though
/// the item itself is there.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct ReviewView {
    id: i64,
    #[from(stars)]
    score: i32,
    comment: Option<String>,
    #[inner_join]
    item: ItemBrief,
    #[left_join]
    labelled: Option<LabelledItem>,
}

/// A review with its item: every join is to-one, so the review's id is
/// unique per row.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct ReviewOf {
    id: i64,
    #[inner_join]
    item: ItemBrief,
}

/// Each item with a review's stars, through a global left join: `None`
/// for an item without reviews.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item, left_join = Review)]
pub struct ItemStars {
    id: i64,
    #[from(Review::stars)]
    stars: Option<i32>,
}

fn brief(id: i64) -> ItemBrief {
    let item = item(id);

    ItemBrief {
        id: item.id,
        name: item.name,
        label: item.label,
    }
}

async fn seed_labels<E: Executor>(e: &E) {
    let label = Label {
        id: 100,
        item_id: 1,
        name: "fruit".into(),
    };

    insert::<Label>()
        .values(&[label])
        .affected()
        .execute(e)
        .await
        .expect("seed a label");
}

/// Plain, renamed and joined fields; a joined field is `None` when a table
/// its model joins inner is missing, even though its base row is there.
pub async fn case_model_fields_and_joins<E: Executor>(e: &E) {
    seed(e).await;
    seed_labels(e).await;

    let rows = select::<ReviewView>()
        .order_by(|r| r.id.asc())
        .all()
        .execute(e)
        .await
        .unwrap();

    assert_eq!(
        rows,
        [
            ReviewView {
                id: 10,
                score: 5,
                comment: Some("great".into()),
                item: brief(1),
                labelled: Some(LabelledItem {
                    id: 1,
                    tag: "fruit".into()
                }),
            },
            ReviewView {
                id: 11,
                score: 2,
                comment: None,
                item: brief(1),
                labelled: Some(LabelledItem {
                    id: 1,
                    tag: "fruit".into()
                }),
            },
            ReviewView {
                id: 12,
                score: 4,
                comment: Some("ok".into()),
                item: brief(3),
                labelled: None,
            },
        ]
    );

    let rows = select::<LabelledItem>().all().execute(e).await.unwrap();

    assert_eq!(
        rows,
        [LabelledItem {
            id: 1,
            tag: "fruit".into()
        }]
    );
}

/// Filters and orderings through the handles of joined fields and of a
/// global join, and the columns of a left-joined table read as `None`.
pub async fn case_model_filters_through_handles<E: Executor>(e: &E) {
    seed(e).await;

    let rows = select::<ReviewView>()
        .filter(|r| r.item.name.eq("apple"))
        .order_by(|r| r.score.desc())
        .all()
        .execute(e)
        .await
        .unwrap();
    let ids: Vec<_> = rows.iter().map(|r| r.id).collect();

    assert_eq!(ids, [10, 11]);

    let rows = select::<ItemStars>()
        .order_by(|i| i.id.asc())
        .order_by(|i| i.stars.desc())
        .all()
        .execute(e)
        .await
        .unwrap();
    let stars: Vec<_> = rows.iter().map(|i| (i.id, i.stars)).collect();

    assert_eq!(
        stars,
        [
            (1, Some(5)),
            (1, Some(2)),
            (2, None),
            (3, Some(4)),
            (4, None)
        ]
    );

    let missing = select::<ItemStars>()
        .filter(|i| i.stars.is_null())
        .exists()
        .execute(e)
        .await
        .unwrap();

    assert!(missing);
}

/// Offset pages with their total and keyset pages count model rows; a
/// keyset over a model that joins to-many needs the joined key.
pub async fn case_model_pages<E: Executor>(e: &E) {
    seed(e).await;

    let page = select::<ReviewView>()
        .order_by(|r| r.id.asc())
        .page(Page::new(2, 0))
        .paged()
        .execute(e)
        .await
        .unwrap();
    let ids: Vec<_> = page.items.iter().map(|r| r.id).collect();

    assert_eq!((ids, page.total), (vec![10, 11], 3));

    let by_id = |after: Option<&Cursor>| {
        select::<ReviewOf>()
            .order_by(|r| r.id.asc())
            .after(after)
            .limit(2)
            .cursor_page()
    };
    let first: CursorPage<ReviewOf> = by_id(None).execute(e).await.unwrap();
    let next = first.next.as_ref().expect("a second page");
    let second = by_id(Some(next)).execute(e).await.unwrap();
    let pages: Vec<Vec<(i64, i64)>> = [&first, &second]
        .iter()
        .map(|p| p.items.iter().map(|r| (r.id, r.item.id)).collect())
        .collect();

    assert_eq!(pages, [vec![(10, 1), (11, 1)], vec![(12, 3)]]);
    assert!(second.next.is_none());

    let error = select::<ReviewView>()
        .order_by(|r| r.id.asc())
        .limit(2)
        .cursor_page()
        .execute(e)
        .await
        .expect_err("a label is joined to-many: a review's id fixes none");

    assert!(
        matches!(
            error.result_error(),
            Some(ResultError::Cursor(CursorError::NotUnique))
        ),
        "{error:?}"
    );
}
