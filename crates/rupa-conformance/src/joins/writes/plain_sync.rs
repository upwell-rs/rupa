//! The same writes with plain sync calls. The other cases reach a sync driver
//! through [`Blocking`](crate::Blocking), which runs a write as async code.

use rupa::sync::Transactional;

use super::*;

/// Inserts a cart with its lists, then saves it with rows added, changed and
/// deleted at both levels, on the freshly reset `e`. A save that fails leaves
/// everything as it was.
pub fn loaded_writes_sync<E: Transactional>(e: &E) {
    let row = insert::<Cart>()
        .value(&new_cart("welcome"))
        .returning_one()
        .execute(e)
        .expect("inserts the cart");
    let id = insert::<Cart>()
        .value(&new_cart("other"))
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
        .one(&cart)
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

    assert_unique_violation(update::<Cart>().one(&failing).execute(e));
    assert_eq!(load(e, 1), cart);
}

fn load<E: Transactional>(e: &E, id: i64) -> CartEdit {
    select::<CartEdit>()
        .filter(|_| Cart::ID.eq(id))
        .one()
        .execute(e)
        .expect("the cart")
}
