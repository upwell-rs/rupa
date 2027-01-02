//! Which rows of a list are its parent's: keys the application supplies,
//! composite keys and the rows of another parent.

use super::*;

/// A listed row of another parent is never changed. Updating it is
/// `NotFound`; with `insert` and a key the application supplies, the update
/// misses and the insert hits the primary key.
pub async fn case_write_a_row_of_another_parent<E: Transactional>(e: &E) {
    let first = stored(e, new_cart("welcome")).await;
    let second = stored(e, new_cart("other")).await;
    let before = tables(e).await;
    let mut lines = second.lines.clone();

    lines.push(first.lines[0].clone());
    lines[2].sku = "stolen".into();

    let keeping = KeepingCart {
        id: 2,
        note: "changed".into(),
        lines,
    };
    let written = update::<Cart>().values(&keeping).execute(e).await;

    assert_not_found(written);
    assert_eq!(tables(e).await, before);

    let mut taking = CartEdit {
        note: "changed".into(),
        ..second
    };

    taking.codes.push(code("welcome", 99));

    let written = update::<Cart>().values(&taking).execute(e).await;

    assert_unique_violation(written);
    assert_eq!(tables(e).await, before);
}

/// A row keyed by the application is updated, and inserted when its parent
/// has none of that key, in one save.
pub async fn case_write_updates_or_inserts_a_supplied_key<E: Transactional>(e: &E) {
    let mut cart = stored(e, new_cart("welcome")).await;

    cart.codes = vec![code("extra", 5), code("welcome", 20)];

    save(e, &cart).await;

    assert_eq!(load(e, 1).await, cart);
}

/// Composite keys: one with the part the parent supplies, and one with two
/// parts of its own, which are compared together. Another parent's rows of
/// the same keys stay as they are.
pub async fn case_write_composite_keys<E: Transactional>(e: &E) {
    let mut first = new_cart("welcome");

    first.slots.push(slot(0, 2, "card"));
    first.options.push(option(0, "colour", "xl", 3));

    let mut first = stored(e, first).await;
    let mut second = new_cart("other");

    second.options.push(option(0, "colour", "xl", 3));

    let second = stored(e, second).await;

    first.slots = vec![slot(9, 2, "bag"), slot(9, 3, "box")];
    first.options = vec![
        option(9, "colour", "red", 4),
        option(9, "size", "s", 5),
        option(9, "size", "xl", 2),
    ];

    save(e, &first).await;

    first.slots = vec![slot(1, 2, "bag"), slot(1, 3, "box")];
    first.options = vec![
        option(1, "colour", "red", 4),
        option(1, "size", "s", 5),
        option(1, "size", "xl", 2),
    ];

    assert_eq!(load(e, 1).await, first);
    assert_eq!(load(e, 2).await, second);
}

/// A line whose save adds and deletes its marks.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartLine, insert(parent = cart_id), update)]
pub struct RemarkedLine {
    #[id]
    id: Option<i64>,
    sku: String,
    qty: i32,
    #[loaded(insert, delete, order_by = id asc)]
    marks: Vec<MarkEdit>,
}

/// A cart whose save changes its lines, and adds and deletes their marks.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct RemarkedCart {
    #[id]
    id: Option<i64>,
    note: String,
    #[loaded(update, order_by = id asc)]
    lines: Vec<RemarkedLine>,
}

/// A cart whose save adds and deletes its lines.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct AdoptingCart {
    #[id]
    id: Option<i64>,
    note: String,
    #[loaded(insert, delete, order_by = id asc)]
    lines: Vec<LineEdit>,
}

/// With `insert` and without `update`, a listed row whose key the database
/// generated must be its parent's. One moved from another parent is
/// `NotFound`, and nothing is deleted, not even under the parent it left.
pub async fn case_write_a_moved_row_is_refused<E: Transactional>(e: &E) {
    let mut first = stored(e, new_cart("welcome")).await;
    let mut second = stored(e, new_cart("other")).await;
    let before = tables(e).await;
    let mut remarked = select::<RemarkedCart>()
        .filter(|_| Cart::ID.eq(1))
        .one()
        .execute(e)
        .await
        .expect("the cart");
    let mark = remarked.lines[0].marks.remove(0);

    remarked.lines[1].marks.push(mark);

    let written = update::<Cart>().values(&remarked).execute(e).await;

    assert_not_found(written);
    assert_eq!(tables(e).await, before);

    let adopting = AdoptingCart {
        id: second.id,
        note: "changed".into(),
        lines: vec![second.lines.remove(1), first.lines.remove(0)],
    };
    let written = update::<Cart>().values(&adopting).execute(e).await;

    assert_not_found(written);
    assert_eq!(tables(e).await, before);
}
