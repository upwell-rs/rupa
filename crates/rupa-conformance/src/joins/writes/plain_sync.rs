//! The same writes with plain sync calls. The other cases reach a sync driver
//! through [`Blocking`](crate::Blocking), which runs a write as async code.

use rupa::sync::Transactional;

use super::*;

/// Inserts a cart with its lists, then saves it with rows added, changed and
/// deleted at both levels, on the freshly reset `e`. A save that fails leaves
/// everything as it was.
pub fn loaded_writes_sync<E: Transactional>(e: &E) {
    let row = insert::<Cart>()
        .values(&new_cart("welcome"))
        .returning_one()
        .execute(e)
        .expect("inserts the cart");
    let id = insert::<Cart>()
        .values(&new_cart("other"))
        .returning_id()
        .execute(e)
        .expect("inserts the cart");

    assert_eq!((row.id, row.note.as_str(), id), (1, "first", 2));

    let other = load(e, 2);
    let mut cart = load(e, 1);

    assert_eq!(
        cart.lines,
        [
            line(1, "bolt", 1, vec![mark(1, "urgent")]),
            line(2, "nut", 2, vec![mark(2, "a"), mark(3, "b")]),
        ]
    );

    cart.note = "changed".into();
    cart.lines = vec![
        line(1, "screw", 3, vec![mark(1, "late"), mark(None, "new")]),
        line(None, "nut", 1, vec![mark(None, "c")]),
    ];
    cart.slots = vec![slot(1, 1, "bag"), slot(1, 2, "card")];
    cart.options.remove(0);
    cart.codes = vec![code("extra", 5)];

    update::<Cart>()
        .values(&cart)
        .execute(e)
        .expect("saves the cart");

    cart.lines[0].marks[1].id = Some(7);
    cart.lines[1].id = Some(5);
    cart.lines[1].marks[0].id = Some(8);

    assert_eq!(load(e, 1), cart);
    assert_eq!(load(e, 2), other);

    let mut failing = cart.clone();

    failing.lines.clear();
    failing.codes.push(code("other", 1));

    assert_unique_violation(update::<Cart>().values(&failing).execute(e));
    assert_eq!(load(e, 1), cart);
}

/// Inserts an order with the rows it joins, over two levels, then saves it,
/// also with a new one, on the freshly reset `e`. A save of a row that is not referred to leaves
/// everything as it was.
pub fn joined_writes_sync<E: Transactional>(e: &E) {
    let id = insert::<CartOrder>()
        .values(&new_order())
        .execute(e)
        .expect("inserts the order");
    let mut order = load_order(e, id);

    assert_eq!(
        order,
        OrderEdit {
            id: Some(1),
            buyer: buyer(1, "Ada", Some(address(1, "Lund"))),
            ..new_order()
        }
    );

    order.note = "changed".into();
    order.buyer = buyer(1, "Bea", Some(address(1, "Malmö")));

    update::<CartOrder>()
        .values(&order)
        .execute(e)
        .expect("saves the order");

    assert_eq!(load_order(e, id), order);

    order.payer = Some(buyer(None, "Cid", None));

    let saved = update::<CartOrder>()
        .values(&order)
        .returning_model()
        .execute(e)
        .expect("saves the order");

    order.payer = Some(buyer(2, "Cid", None));

    assert_eq!(saved, order);
    assert_eq!(load_order(e, id), order);

    let refused = OrderEdit {
        note: "refused".into(),
        payer: Some(buyer(1, "Stolen", None)),
        ..order.clone()
    };

    assert_not_linked(update::<CartOrder>().values(&refused).execute(e));
    assert_eq!(load_order(e, id), order);
}

fn load_order<E: Transactional>(e: &E, id: i64) -> OrderEdit {
    select::<OrderEdit>()
        .filter(|_| CartOrder::ID.eq(id))
        .one()
        .execute(e)
        .expect("the order")
}

fn load<E: Transactional>(e: &E, id: i64) -> CartEdit {
    select::<CartEdit>()
        .filter(|_| Cart::ID.eq(id))
        .one()
        .execute(e)
        .expect("the cart")
}
