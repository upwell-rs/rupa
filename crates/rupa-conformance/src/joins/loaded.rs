//! `#[loaded]` fields: the rows that refer to a model's rows, read by one
//! more statement per field, the same on every backend.

use super::models::seed_labels;
use super::*;

/// A review's id and stars.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Review)]
pub struct Stars {
    id: i64,
    stars: i32,
}

/// An item with its reviews, best first; its best review of four stars or
/// more; and its label, if it has one.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Item)]
pub struct ItemLoaded {
    id: i64,
    #[loaded(order_by = stars desc)]
    reviews: Vec<Stars>,
    #[loaded(filter = stars >= 4, order_by = stars desc, limit = 1)]
    best: Vec<Review>,
    #[loaded]
    label: Option<Label>,
}

fn stars(id: i64) -> Stars {
    let review = review(id);

    Stars {
        id: review.id,
        stars: review.stars,
    }
}

fn loaded(id: i64, reviews: &[i64], best: &[i64], label: Option<Label>) -> ItemLoaded {
    ItemLoaded {
        id,
        reviews: reviews.iter().copied().map(stars).collect(),
        best: best.iter().copied().map(review).collect(),
        label,
    }
}

/// Every item with its reviews and label, each item with none of them
/// empty; and a page, which loads for its own rows only.
pub async fn case_model_loaded<E: Executor>(e: &E) {
    seed(e).await;
    seed_labels(e).await;

    let fruit = Label {
        id: 100,
        item_id: 1,
        name: "fruit".into(),
    };
    let rows = select::<ItemLoaded>()
        .order_by(|i| i.id.asc())
        .all()
        .execute(e)
        .await
        .unwrap();

    assert_eq!(
        rows,
        [
            loaded(1, &[10, 11], &[10], Some(fruit)),
            loaded(2, &[], &[], None),
            loaded(3, &[12], &[12], None),
            loaded(4, &[], &[], None),
        ]
    );

    let page = select::<ItemLoaded>()
        .order_by(|i| i.id.desc())
        .page(Page::first(2))
        .paged()
        .execute(e)
        .await
        .unwrap();

    assert_eq!(page.total, 4);
    assert_eq!(
        page.items,
        [loaded(4, &[], &[], None), loaded(3, &[12], &[12], None)]
    );
}
