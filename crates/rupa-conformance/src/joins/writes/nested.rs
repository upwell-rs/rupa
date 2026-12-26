//! What saving a model does to the rows of its lists.

use super::*;

/// The keys the database generates reach the rows that refer to them, over
/// two levels, and the cart's key reaches every list.
pub async fn case_write_generated_keys<E: Transactional>(e: &E) {
    let first = stored(e, new_cart("welcome")).await;

    let expected = CartEdit {
        id: Some(1),
        lines: vec![
            line(1, "bolt", 1, vec![mark(1, "urgent")]),
            line(2, "nut", 2, vec![mark(2, "a"), mark(3, "b")]),
        ],
        slots: vec![slot(1, 1, "gift")],
        options: vec![option(1, "colour", "red", 1), option(1, "size", "xl", 2)],
        ..new_cart("welcome")
    };

    assert_eq!(first, expected);

    let second = stored(e, new_cart("other")).await;

    let marks: Vec<_> = tables(e)
        .await
        .marks
        .into_iter()
        .map(|m| (m.line_id, m.label))
        .collect();

    assert_eq!(second.id, Some(2));
    assert_eq!(
        marks[3..],
        [(3, "urgent".into()), (4, "a".into()), (4, "b".into())]
    );
}

/// The finishers of an insert are about the cart's own row, and its lists are
/// written with each of them.
pub async fn case_write_returns_the_row_or_its_id<E: Transactional>(e: &E) {
    let row = insert::<Cart>()
        .values(&new_cart("welcome"))
        .returning_one()
        .execute(e)
        .await
        .expect("inserts the cart");
    let id = insert::<Cart>()
        .values(&new_cart("other"))
        .returning_id()
        .execute(e)
        .await
        .expect("inserts the cart");
    let both = [new_cart("third"), new_cart("fourth")];
    let ids = insert::<Cart>()
        .values(&both)
        .execute(e)
        .await
        .expect("inserts the carts");

    assert_eq!((row.id, row.note.as_str()), (1, "first"));
    assert_eq!((id, ids), (2, vec![3, 4]));

    for (id, code) in [(1, "welcome"), (2, "other"), (3, "third"), (4, "fourth")] {
        let cart = load(e, id).await;

        assert_eq!((cart.lines.len(), cart.slots.len()), (2, 1));
        assert_eq!(cart.lines[1].marks.len(), 2);
        assert_eq!(cart.codes[0].code, code);
    }
}

/// Saving a model as it was read changes nothing, and succeeds.
pub async fn case_write_unchanged<E: Transactional>(e: &E) {
    let cart = stored(e, new_cart("welcome")).await;
    let before = tables(e).await;

    save(e, &cart).await;

    assert_eq!(tables(e).await, before);
    assert_eq!(load(e, 1).await, cart);
}

/// Listed rows are added and changed at both levels. A line the list lacks
/// is kept by a field without `delete`, and deleted by one with it, as are
/// all rows of an emptied list.
pub async fn case_write_adds_changes_and_removes<E: Transactional>(e: &E) {
    let cart = stored(e, new_cart("welcome")).await;
    let keeping = KeepingCart {
        id: 1,
        note: "second".into(),
        lines: vec![
            line(1, "screw", 3, vec![mark(None, "late")]),
            line(None, "washer", 1, vec![mark(None, "new")]),
        ],
    };

    save(e, &keeping).await;

    let mut kept = load(e, 1).await;

    assert_eq!(
        kept,
        CartEdit {
            note: "second".into(),
            lines: vec![
                line(1, "screw", 3, vec![mark(4, "late")]),
                cart.lines[1].clone(),
                line(3, "washer", 1, vec![mark(5, "new")]),
            ],
            ..cart
        }
    );

    kept.lines.remove(1);

    save(e, &kept).await;

    assert_eq!(load(e, 1).await, kept);

    let emptied = CartEdit {
        lines: Vec::new(),
        slots: Vec::new(),
        options: Vec::new(),
        codes: Vec::new(),
        ..kept
    };

    save(e, &emptied).await;

    assert_eq!(load(e, 1).await, emptied);
}

/// A delete respects the field's `filter`: rows it hides stay.
pub async fn case_write_delete_keeps_filtered_rows<E: Transactional>(e: &E) {
    let mut cart = new_cart("welcome");

    cart.lines.push(line(None, "spare", 0, Vec::new()));

    let cart = stored(e, cart).await;
    let mut stocked = StockedCart {
        id: 1,
        note: cart.note,
        lines: vec![LineKey { id: 1, qty: 1 }],
    };

    save(e, &stocked).await;

    assert_eq!(line_ids(e).await, [1, 3]);

    stocked.lines.clear();

    save(e, &stocked).await;

    assert_eq!(line_ids(e).await, [3]);
}

/// A delete on a child model with an inner join keeps the rows the join
/// hides, whether the list names rows or is empty.
pub async fn case_write_delete_keeps_rows_a_join_hides<E: Transactional>(e: &E) {
    seed(e).await;

    let cart = CartNote {
        id: None,
        note: "first".into(),
    };
    let cart_id = add(e, &cart).await;
    let sold = |sku: &str, item_id: Option<i64>| CartLine {
        id: 0,
        cart_id,
        sku: sku.into(),
        qty: 1,
        item_id,
    };

    insert::<CartLine>()
        .values(&[
            sold("apple", Some(1)),
            sold("unknown", None),
            sold("banana", Some(2)),
        ])
        .affected()
        .execute(e)
        .await
        .expect("lines");

    let mut loaded = select::<SoldCart>()
        .one()
        .execute(e)
        .await
        .expect("the cart");
    let listed: Vec<_> = loaded.lines.iter().map(|l| l.id).collect();

    assert_eq!(listed, [1, 3]);

    loaded.lines.truncate(1);

    save(e, &loaded).await;

    assert_eq!(line_ids(e).await, [1, 2]);

    loaded.lines.clear();

    save(e, &loaded).await;

    assert_eq!(line_ids(e).await, [2]);
}

/// A unique value that a delete frees is used again in the same save.
pub async fn case_write_reuses_a_freed_unique_value<E: Transactional>(e: &E) {
    let mut cart = stored(e, new_cart("welcome")).await;

    cart.lines[0] = line(None, "bolt", 5, Vec::new());

    save(e, &cart).await;

    cart.lines.rotate_left(1);
    cart.lines[1].id = Some(3);

    assert_eq!(load(e, 1).await, cart);
}

async fn line_ids<E: Executor>(e: &E) -> Vec<i64> {
    lines(e).await.iter().map(|l| l.id).collect()
}
