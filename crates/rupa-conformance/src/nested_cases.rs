//! Writing a model with nested rows through the methods that take a flat
//! shape, and the id of a flat insert. They need a transactional executor.

use rupa::WriteError;

use super::*;
use crate::nested_fixture::{Consignment, ConsignmentItem, NewConsignment, PackedConsignment};

/// The consignment `id` as the database stores it. The memory backend has no
/// defaults: it counts a generated column up.
fn stored<E: Executor>(e: &E, id: i64, label: &str) -> Consignment {
    let revision = match e.dialect().id() {
        DialectId::Memory => i32::try_from(id).expect("a small id"),
        _ => 7,
    };

    Consignment {
        id,
        label: label.into(),
        revision,
    }
}

async fn consignments<E: Executor>(e: &E) -> Vec<Consignment> {
    select::<Consignment>()
        .order_by(Consignment::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("select consignments")
}

/// Every item: its consignment, its number and its name.
async fn items<E: Executor>(e: &E) -> Vec<(i64, i64, String)> {
    let items = select::<ConsignmentItem>()
        .order_by(ConsignmentItem::CONSIGNMENT_ID.asc())
        .order_by(ConsignmentItem::NUMBER.asc())
        .all()
        .execute(e)
        .await
        .expect("select items");

    items
        .into_iter()
        .map(|item| (item.consignment_id, item.number, item.name))
        .collect()
}

fn item(consignment: i64, number: i64, name: &str) -> (i64, i64, String) {
    (consignment, number, name.into())
}

pub async fn nested_a_flat_insert_returns_its_id<E: Transactional>(e: &E) {
    let supplied = ConsignmentItem {
        consignment_id: 2,
        number: 5,
        name: "pen".into(),
    };

    for expected in 1..=2 {
        let new = NewConsignment {
            label: "flat".into(),
        };

        let id = insert::<Consignment>()
            .values(&new)
            .returning_id()
            .execute(e)
            .await
            .expect("inserts");

        assert_eq!(id, expected);
    }

    let id = insert::<ConsignmentItem>()
        .values(&supplied)
        .returning_id()
        .execute(e)
        .await
        .expect("inserts");

    assert_eq!(id, (2, 5));
}

pub async fn nested_an_insert_returns_its_id_and_writes_every_row<E: Transactional>(e: &E) {
    let id = insert::<Consignment>()
        .values(&PackedConsignment::new("a", &["pen", "ink"]))
        .execute(e)
        .await
        .expect("inserts");

    let named = insert::<Consignment>()
        .values(&PackedConsignment::new("b", &["cup"]))
        .returning_id()
        .execute(e)
        .await
        .expect("inserts");

    assert_eq!((id, named), (1, 2));
    assert_eq!(
        consignments(e).await,
        [stored(e, 1, "a"), stored(e, 2, "b")]
    );
    assert_eq!(
        items(e).await,
        [item(1, 1, "pen"), item(1, 2, "ink"), item(2, 1, "cup")]
    );
}

pub async fn nested_an_insert_returns_its_row_with_generated_values<E: Transactional>(e: &E) {
    let row = insert::<Consignment>()
        .values(&PackedConsignment::new("a", &["pen"]))
        .returning_one()
        .execute(e)
        .await
        .expect("inserts");

    assert_eq!(row, stored(e, 1, "a"));
    assert_eq!(items(e).await, [item(1, 1, "pen")]);
}

pub async fn nested_inserts_return_their_ids_rows_or_count<E: Transactional>(e: &E) {
    let two = [
        PackedConsignment::new("a", &["pen"]),
        PackedConsignment::new("b", &["ink"]),
    ];

    let ids = insert::<Consignment>()
        .values(&two)
        .execute(e)
        .await
        .expect("inserts");
    let rows = insert::<Consignment>()
        .values(&two)
        .returning_all()
        .execute(e)
        .await
        .expect("inserts");
    let count = insert::<Consignment>()
        .values(&two)
        .affected()
        .execute(e)
        .await
        .expect("inserts");

    assert_eq!(ids, [1, 2]);
    assert_eq!(rows, [stored(e, 3, "a"), stored(e, 4, "b")]);
    assert_eq!(count, 2);
    assert_eq!(items(e).await.len(), 6);
}

pub async fn nested_an_insert_of_several_rows_for_one_keeps_nothing<E: Transactional>(e: &E) {
    let two = [
        PackedConsignment::new("a", &["pen"]),
        PackedConsignment::new("b", &["ink"]),
    ];

    let refused = insert::<Consignment>()
        .values(&two)
        .returning::<Consignment>()
        .execute(e)
        .await;

    assert!(matches!(result_error(refused), ResultError::TooManyRows));
    assert_eq!(consignments(e).await, []);
    assert_eq!(items(e).await, []);
}

pub async fn nested_an_update_writes_every_row<E: Transactional>(e: &E) {
    let edited = PackedConsignment {
        id: Some(1),
        ..PackedConsignment::new("b", &["pen"])
    };

    insert::<Consignment>()
        .values(&PackedConsignment::new("a", &[]))
        .execute(e)
        .await
        .expect("inserts");
    update::<Consignment>()
        .values(&edited)
        .execute(e)
        .await
        .expect("updates");

    let missing = update::<Consignment>()
        .values(&PackedConsignment {
            id: Some(9),
            ..edited
        })
        .execute(e)
        .await;

    assert!(matches!(
        result_error(missing),
        ResultError::Write(WriteError::NotFound { .. })
    ));
    assert_eq!(consignments(e).await, [stored(e, 1, "b")]);
    assert_eq!(items(e).await, [item(1, 1, "pen")]);
}
