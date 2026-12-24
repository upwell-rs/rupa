//! What saving a model does to the rows it joins.

use super::joined_models::order_as;
use super::*;

/// The joined rows are written first, over two levels, and the keys the
/// database generates for them reach the rows that refer to them. A left join
/// without a row stores `NULL`.
pub async fn case_write_joined_insert<E: Transactional>(e: &E) {
    seed_buyers(e).await;

    let first = place(e, &new_order()).await;
    let paid = OrderEdit {
        note: "second".into(),
        buyer: buyer(None, "Bea", None),
        payer: Some(buyer(None, "Cid", Some(address(None, "Kiruna")))),
        ..new_order()
    };
    let second = place(e, &paid).await;

    assert_eq!((first, second), (1, 2));
    assert_eq!(
        orders(e).await,
        Orders {
            orders: vec![
                order_row(1, "first", 2, None),
                order_row(2, "second", 3, Some(4)),
            ],
            buyers: vec![
                buyer_row(1, "Old", None),
                buyer_row(2, "Ada", Some(3)),
                buyer_row(3, "Bea", None),
                buyer_row(4, "Cid", Some(4)),
            ],
            addresses: vec![
                address_row(1, "Umeå"),
                address_row(2, "Visby"),
                address_row(3, "Lund"),
                address_row(4, "Kiruna"),
            ],
        }
    );
    assert_eq!(
        order_as!(OrderEdit, e, first),
        OrderEdit {
            id: Some(1),
            buyer: buyer(2, "Ada", Some(address(3, "Lund"))),
            ..new_order()
        }
    );
}

/// Each model of `.values(..)` adds joined rows of its own, equal ones too.
pub async fn case_write_joined_insert_of_several<E: Transactional>(e: &E) {
    let ids = insert::<CartOrder>()
        .values(&[new_order(), new_order()])
        .execute(e)
        .await
        .expect("inserts the orders");

    assert_eq!(ids, [1, 2]);

    let stored = orders(e).await;
    let buyer_ids: Vec<_> = stored.orders.iter().map(|o| o.buyer_id).collect();
    let address_ids: Vec<_> = stored.buyers.iter().map(|b| b.address_id).collect();

    assert_eq!(buyer_ids, [1, 2]);
    assert_eq!(address_ids, [Some(1), Some(2)]);
    assert_eq!(stored.addresses.len(), 2);
}

/// An update changes the joined rows, over two levels. The model holds none
/// of the referring columns, so they are read. `None` changes nothing, and
/// saving what was read changes nothing either.
pub async fn case_write_joined_update<E: Transactional>(e: &E) {
    seed_buyers(e).await;

    let paid = OrderEdit {
        payer: Some(buyer(None, "Cid", None)),
        ..new_order()
    };
    let id = place(e, &paid).await;
    let mut order = order_as!(OrderEdit, e, id);
    let before = orders(e).await;

    save(e, &order).await;

    assert_eq!(orders(e).await, before);

    order.note = "changed".into();
    order.buyer = buyer(order.buyer.id, "Bea", Some(address(3, "Malmö")));
    order.payer = Some(buyer(3, "Dan", None));

    save(e, &order).await;

    assert_eq!(order_as!(OrderEdit, e, id), order);

    let changed = orders(e).await;
    let unjoined = OrderEdit {
        buyer: buyer(2, "Bea", None),
        payer: None,
        ..order
    };

    save(e, &unjoined).await;

    assert_eq!(orders(e).await, changed);
}

/// A joined row the model's own row does not refer to, another one or any
/// where the column is `NULL`, is `NotLinked`, and nothing of the save is
/// stored.
pub async fn case_write_joined_row_not_referred_to<E: Transactional>(e: &E) {
    seed_buyers(e).await;

    let id = place(e, &new_order()).await;
    let order = order_as!(OrderEdit, e, id);
    let before = orders(e).await;
    let foreign = OrderEdit {
        note: "changed".into(),
        buyer: buyer(1, "Stolen", None),
        ..order.clone()
    };
    let unreferred = OrderEdit {
        note: "changed".into(),
        buyer: buyer(2, "Bea", Some(address(3, "Malmö"))),
        payer: Some(buyer(1, "Stolen", None)),
        ..order.clone()
    };
    let foreign_address = OrderEdit {
        note: "changed".into(),
        buyer: buyer(2, "Bea", Some(address(1, "Stolen"))),
        ..order
    };

    for refused in [foreign, unreferred, foreign_address] {
        let written = update::<CartOrder>().one(&refused).execute(e).await;

        assert_not_linked(written);
        assert_eq!(orders(e).await, before);
    }
}

/// A plain field has the model's own row refer to another stored row, or to
/// one where it referred to none, and the edits of the joined field are
/// written to that row.
pub async fn case_write_joined_row_moved_to<E: Transactional>(e: &E) {
    seed_buyers(e).await;

    let id = place(e, &new_order()).await;
    let other = RoutedOrder {
        id: Some(id),
        note: "moved".into(),
        buyer_id: 1,
        payer_id: Some(2),
        buyer: buyer(1, "Renamed", None),
        payer: Some(buyer(2, "Payer", None)),
    };

    save(e, &other).await;

    let stored = orders(e).await;

    assert_eq!(stored.orders, [order_row(id, "moved", 1, Some(2))]);
    assert_eq!(
        stored.buyers,
        [
            buyer_row(1, "Renamed", None),
            buyer_row(2, "Payer", Some(3))
        ]
    );
}

/// A joined row keyed by two columns the application supplies: inserted,
/// updated, and refused where either part differs from what is referred to.
pub async fn case_write_joined_composite_key<E: Transactional>(e: &E) {
    seed_buyers(e).await;

    let seated = SeatedOrder {
        id: None,
        note: "first".into(),
        buyer_id: 1,
        seat: Some(slot(7, 2, "gift")),
    };
    let id = insert::<CartOrder>()
        .value(&seated)
        .execute(e)
        .await
        .expect("inserts the order");
    let unseated = SeatedOrder {
        seat: None,
        ..seated.clone()
    };
    let unseated_id = insert::<CartOrder>()
        .value(&unseated)
        .execute(e)
        .await
        .expect("inserts the order");

    for other in [slot(7, 3, "other slot"), slot(8, 2, "other cart")] {
        insert::<CartSlot>()
            .value(&other)
            .affected()
            .execute(e)
            .await
            .expect("inserts a slot");
    }

    let stored = order_as!(SeatedOrder, e, id);

    assert_eq!(
        stored,
        SeatedOrder {
            id: Some(id),
            ..seated.clone()
        }
    );
    assert_eq!(order_as!(SeatedOrder, e, unseated_id).seat, None);

    let renamed = SeatedOrder {
        seat: Some(slot(7, 2, "bag")),
        ..stored
    };

    save(e, &renamed).await;

    assert_eq!(order_as!(SeatedOrder, e, id), renamed);

    let before = (orders(e).await, slot_names(e).await);

    for seat in [slot(7, 3, "stolen"), slot(8, 2, "stolen")] {
        let refused = SeatedOrder {
            note: "changed".into(),
            seat: Some(seat),
            ..renamed.clone()
        };
        let written = update::<CartOrder>().one(&refused).execute(e).await;

        assert_not_linked(written);
        assert_eq!((orders(e).await, slot_names(e).await), before);
    }

    let written = insert::<CartOrder>().value(&seated).execute(e).await;

    assert_unique_violation(written);
    assert_eq!((orders(e).await, slot_names(e).await), before);
}

/// When the model's own insert fails, the joined rows inserted before it are
/// undone.
pub async fn case_write_joined_insert_undone<E: Transactional>(e: &E) {
    seed_buyers(e).await;

    let before = orders(e).await;
    let billed = BilledOrder {
        id: None,
        note: "first".into(),
        buyer: buyer(None, "Ada", Some(address(None, "Lund"))),
        payer_id: Some(99),
    };
    let written = insert::<CartOrder>().value(&billed).execute(e).await;
    let error = written.expect_err("a missing payer");

    assert_eq!(
        error.kind(),
        ErrorKind::Constraint(ConstraintKind::ForeignKey),
        "{error}"
    );
    assert_eq!(orders(e).await, before);
}

/// The names of the stored slots, by key.
async fn slot_names<E: Executor>(e: &E) -> Vec<String> {
    select::<CartSlot>()
        .order_by(CartSlot::CART_ID.asc())
        .order_by(CartSlot::SLOT.asc())
        .all()
        .execute(e)
        .await
        .expect("slots")
        .into_iter()
        .map(|s| s.name)
        .collect()
}
