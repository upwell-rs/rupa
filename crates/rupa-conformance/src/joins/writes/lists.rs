//! Carts with several lists of one table, and with lists that only add rows.

use super::*;

/// A cart with its lines in two lists, by whether they are in stock.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct SplitCart {
    #[id]
    id: Option<i64>,
    note: String,
    #[loaded(insert, update, delete, filter = qty > 0, order_by = id asc)]
    stocked: Vec<LineEdit>,
    #[loaded(insert, update, delete, filter = qty == 0, order_by = id asc)]
    empty: Vec<LineEdit>,
}

/// A cart whose save adds slots and codes, and replaces the codes.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct AddingCart {
    #[id]
    id: Option<i64>,
    note: String,
    #[loaded(insert, order_by = slot asc)]
    slots: Vec<SlotEdit>,
    #[loaded(insert, delete, order_by = code asc)]
    codes: Vec<CodeEdit>,
}

/// Inserts a cart with a stocked line and an empty one, and reads it back.
async fn split<E: Transactional>(e: &E) -> SplitCart {
    let cart = SplitCart {
        id: None,
        note: "first".into(),
        stocked: vec![line(None, "bolt", 1, vec![mark(None, "urgent")])],
        empty: vec![line(None, "nut", 0, Vec::new())],
    };

    insert::<Cart>()
        .values(&cart)
        .affected()
        .execute(e)
        .await
        .expect("inserts the cart");

    load_split(e).await
}

async fn load_split<E: Executor>(e: &E) -> SplitCart {
    select::<SplitCart>()
        .one()
        .execute(e)
        .await
        .expect("the cart")
}

/// A save deletes from every list before it writes a row: a unique value
/// freed from the second list is used in the first, and a new row of the
/// first list that the second would load is not deleted.
pub async fn case_write_deletes_from_every_list_first<E: Transactional>(e: &E) {
    let mut cart = split(e).await;

    cart.empty.clear();
    cart.stocked.push(line(None, "nut", 2, Vec::new()));

    save(e, &cart).await;

    let saved = load_split(e).await;

    cart.stocked[1].id = saved.stocked[1].id;

    assert_eq!(saved, cart);

    cart.stocked.push(line(None, "late", 0, Vec::new()));

    save(e, &cart).await;

    let saved = load_split(e).await;

    cart.empty = cart.stocked.split_off(2);
    cart.empty[0].id = saved.empty[0].id;

    assert_eq!(saved, cart);
}

/// A stored row moved from one list to another of its table is updated: the
/// columns its model does not have and the rows below it stay.
pub async fn case_write_moves_a_row_between_lists<E: Transactional>(e: &E) {
    seed(e).await;

    let mut cart = split(e).await;

    update::<CartLine>()
        .set(CartLine::ITEM_ID, &Some(1))
        .filter(CartLine::ID.eq(1))
        .affected()
        .execute(e)
        .await
        .expect("sells an item");

    let mut moved = cart.stocked.remove(0);

    moved.qty = 0;
    cart.empty.insert(0, moved);

    save(e, &cart).await;

    let items: Vec<_> = lines(e).await.iter().map(|l| (l.id, l.item_id)).collect();

    assert_eq!(load_split(e).await, cart);
    assert_eq!(items, [(1, Some(1)), (2, None)]);
}

/// `insert` without `update` adds the listed rows that the parent does not
/// have, by a key the application supplies, and leaves the others as they
/// are; `delete` beside it removes those not listed.
pub async fn case_write_insert_alone_adds_missing_rows<E: Transactional>(e: &E) {
    let before = stored(e, new_cart("welcome")).await;
    let adding = AddingCart {
        id: before.id,
        note: "second".into(),
        slots: vec![slot(1, 1, "changed"), slot(1, 2, "card")],
        codes: vec![code("welcome", 99), code("extra", 5)],
    };

    save(e, &adding).await;

    let mut expected = CartEdit {
        note: "second".into(),
        slots: vec![slot(1, 1, "gift"), slot(1, 2, "card")],
        codes: vec![code("extra", 5), code("welcome", 10)],
        ..before
    };

    assert_eq!(load(e, 1).await, expected);

    let replacing = AddingCart {
        codes: vec![code("extra", 0), code("new", 1)],
        ..adding
    };

    save(e, &replacing).await;

    expected.codes = vec![code("extra", 5), code("new", 1)];

    assert_eq!(load(e, 1).await, expected);
}
