//! Carts with lists that only add rows.

use super::*;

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
