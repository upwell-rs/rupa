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

/// A note of no key yet.
pub(super) fn note(note: &str) -> CartNote {
    CartNote {
        id: None,
        note: note.into(),
    }
}

/// A model that writes only its own row gives itself back too, and so does
/// an entity.
pub async fn case_write_returns_a_flat_model<E: Transactional>(e: &E) {
    let first = insert::<Cart>()
        .value(&note("first"))
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the cart");

    assert_eq!(
        first,
        CartNote {
            id: Some(1),
            ..note("first")
        }
    );

    let entity = Cart {
        id: 0,
        note: "second".into(),
    };
    let second = insert::<Cart>()
        .value(&entity)
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the cart");

    assert_eq!(second, Cart { id: 2, ..entity });

    let several = insert::<Cart>()
        .values(&[note("a"), note("b")])
        .returning_model()
        .execute(e)
        .await;

    assert!(matches!(
        result_error(several),
        ResultError::Write(WriteError::NotOneRow { rows: 2, .. })
    ));
}

/// The note of a cart as a group of its own, which is an insert shape too.
#[derive(Debug, Clone, PartialEq, rupa::Insertable, rupa::Model)]
#[insertable(entity = Cart)]
#[model(entity = Cart)]
pub struct GroupedNote {
    #[group_by(note)]
    note: String,
}

/// A note grouped by its key, since one field is an aggregate, which is an
/// insert shape too.
#[derive(Debug, Clone, PartialEq, rupa::Insertable, rupa::Model)]
#[insertable(entity = Note)]
#[model(entity = Note)]
pub struct LongestNote {
    title: String,
    #[max(body)]
    body: Option<String>,
    pinned: bool,
}

/// A grouped model is read back as the group of its own row alone.
pub async fn case_write_returns_a_grouped_model<E: Transactional>(e: &E) {
    add(e, &note("same")).await;

    let grouped = GroupedNote {
        note: "same".into(),
    };
    let read = insert::<Cart>()
        .value(&grouped)
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the cart");

    assert_eq!(read, grouped);

    let longest = LongestNote {
        title: "a".into(),
        body: Some("b".into()),
        pinned: false,
    };
    let read = insert::<Note>()
        .value(&longest)
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the note");

    assert_eq!(read, longest);
}
