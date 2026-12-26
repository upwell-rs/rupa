//! A write that fails leaves nothing behind.

use rupa::core::__macro_support::complete_write_dyn_awaited;
use rupa::core::DynConnection;
use rupa::core::exec::Awaited;

use super::*;

/// `cart` changed at every level, with a new code that another cart holds:
/// the last statement of its save fails.
fn failing(cart: &CartEdit, taken: &str) -> CartEdit {
    let mut cart = cart.clone();

    cart.note = "changed".into();
    cart.lines.remove(1);
    cart.lines[0].sku = "screw".into();
    cart.lines[0].marks = vec![mark(None, "late")];
    cart.lines.push(line(None, "washer", 1, Vec::new()));
    cart.slots[0].name = "bag".into();
    cart.options.clear();
    cart.codes.push(code(taken, 1));

    cart
}

/// When the last statement of an update or an insert fails, what the earlier
/// ones did is undone.
pub async fn case_write_failure_leaves_nothing<E: Transactional>(e: &E) {
    let cart = stored(e, new_cart("welcome")).await;

    stored(e, new_cart("other")).await;

    let before = tables(e).await;
    let written = update::<Cart>()
        .values(&failing(&cart, "other"))
        .execute(e)
        .await;

    assert_unique_violation(written);
    assert_eq!(tables(e).await, before);

    let written = insert::<Cart>().values(&new_cart("other")).execute(e).await;

    assert_unique_violation(written);
    assert_eq!(tables(e).await, before);
}

/// In an open transaction, a write that fails undoes its own statements
/// only and leaves the transaction usable, and one that succeeds is part of
/// the transaction.
pub async fn case_write_inside_a_transaction<E: Transactional>(e: &E) {
    let mut kept = stored(e, new_cart("welcome")).await;

    stored(e, new_cart("other")).await;

    let before = tables(e).await;
    let tx = e.begin().await.expect("begins");

    kept.note = "kept".into();

    save(&tx, &kept).await;

    let written = update::<Cart>()
        .values(&failing(&kept, "other"))
        .execute(&tx)
        .await;

    assert_unique_violation(written);

    kept.lines[0].qty = 7;

    save(&tx, &kept).await;

    tx.commit().await.expect("commits");

    let committed = tables(e).await;

    assert_eq!(load(e, 1).await, kept);
    assert_ne!(committed, before);

    let tx = e.begin().await.expect("begins");
    let emptied = CartEdit {
        lines: Vec::new(),
        ..kept
    };

    save(&tx, &emptied).await;

    tx.rollback().await.expect("rolls back");

    assert_eq!(tables(e).await, committed);
}

/// Behind `&dyn DynConnection`, which names no type of the write, it is all
/// or nothing as well: on the executor itself and on an open transaction.
pub async fn case_write_through_a_dyn_connection<E: Transactional>(e: &E) {
    let conn: &dyn DynConnection<Awaited> = e;
    let id = complete_write_dyn_awaited(conn, insert::<Cart>().values(&new_cart("welcome")))
        .await
        .expect("inserts the cart");

    assert_eq!(id, 1);

    let before = tables(e).await;
    let taken = insert::<Cart>().values(&new_cart("welcome"));
    let written = complete_write_dyn_awaited(conn, taken.returning_model()).await;

    assert_unique_violation(written);
    assert_eq!(tables(e).await, before);

    let tx = e.begin().await.expect("begins");
    let conn: &dyn DynConnection<Awaited> = &tx;
    let taken = insert::<Cart>().values(&new_cart("welcome"));

    assert_unique_violation(complete_write_dyn_awaited(conn, taken).await);

    let mut cart = load(&tx, 1).await;

    cart.lines.truncate(1);

    let write = update::<Cart>().values(&cart).returning_model();
    let saved = complete_write_dyn_awaited(conn, write)
        .await
        .expect("saves the cart");

    tx.commit().await.expect("commits");

    assert_eq!(saved, cart);
    assert_eq!(load(e, 1).await, cart);
}
