//! A write that fails leaves nothing behind.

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
        .one(&failing(&cart, "other"))
        .execute(e)
        .await;

    assert_unique_violation(written);
    assert_eq!(tables(e).await, before);

    let written = insert::<Cart>().value(&new_cart("other")).execute(e).await;

    assert_unique_violation(written);
    assert_eq!(tables(e).await, before);
}

/// In an open transaction, a write that fails undoes its own statements
/// only and leaves the transaction usable, and one that succeeds is part of
/// the transaction.
pub async fn case_write_inside_a_transaction<E: Transactional>(e: &E) {
    let cart = stored(e, new_cart("welcome")).await;

    stored(e, new_cart("other")).await;

    let before = tables(e).await;
    let tx = e.begin().await.expect("begins");
    let mut kept = cart.clone();

    kept.note = "kept".into();

    save(&tx, &kept).await;

    let written = update::<Cart>()
        .one(&failing(&kept, "other"))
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
