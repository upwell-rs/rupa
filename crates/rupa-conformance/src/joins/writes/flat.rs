//! A model without nested fields, which is written as any other shape.

use super::*;

/// Updates the row of `cart`, and gives how many rows it matched.
async fn change<E: Executor>(e: &E, cart: &CartNote) -> u64 {
    update::<Cart>()
        .one(cart)
        .affected()
        .execute(e)
        .await
        .expect("updates the cart")
}

/// An insert gives the key the database generated, an update changes that
/// row, and an update of a row that is not there matches none.
pub async fn case_write_flat_model<E: Transactional>(e: &E) {
    let mut first = CartNote {
        id: None,
        note: "first".into(),
    };
    let second = CartNote {
        id: None,
        note: "second".into(),
    };

    let first_id = add(e, &first).await;
    let second_id = add(e, &second).await;

    assert_eq!((first_id, second_id), (1, 2));

    first.id = Some(first_id);
    first.note = "changed".into();

    let changed = change(e, &first).await;

    let missing = CartNote {
        id: Some(99),
        note: "nobody".into(),
    };
    let unmatched = change(e, &missing).await;

    assert_eq!((changed, unmatched), (1, 0));

    let rows = select::<CartNote>()
        .order_by(|c| c.id.asc())
        .all()
        .execute(e)
        .await
        .expect("carts");

    assert_eq!(
        rows,
        [
            first,
            CartNote {
                id: Some(second_id),
                ..second
            }
        ]
    );
}
