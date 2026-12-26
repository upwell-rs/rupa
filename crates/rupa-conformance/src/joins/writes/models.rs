//! The models the write cases save, and what the tables hold after.

use super::super::models::ItemBrief;
use super::*;

/// A mark, whose `line_id` a save takes from its line.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartMark, insert(parent = line_id), update)]
pub struct MarkEdit {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) label: String,
}

/// A line with its marks, whose `cart_id` a save takes from the cart.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartLine, insert(parent = cart_id), update)]
pub struct LineEdit {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) sku: String,
    pub(super) qty: i32,
    #[loaded(insert, update, delete, order_by = id asc)]
    pub(super) marks: Vec<MarkEdit>,
}

/// A slot, whose `cart_id` a save takes from the cart.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartSlot, insert, update)]
pub struct SlotEdit {
    #[id]
    pub(super) cart_id: i64,
    #[id]
    pub(super) slot: i32,
    pub(super) name: String,
}

/// An option, whose `cart_id` a save takes from the cart.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartOption, insert, update)]
pub struct OptionEdit {
    #[id]
    pub(super) cart_id: i64,
    #[id]
    pub(super) kind: String,
    #[id]
    pub(super) code: String,
    pub(super) amount: i32,
}

/// A code, a key the application supplies, under a cart.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCode, insert(parent = cart_id), update)]
pub struct CodeEdit {
    #[id]
    pub(super) code: String,
    pub(super) amount: i32,
}

/// A cart with every list, each with every option.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct CartEdit {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) note: String,
    #[loaded(insert, update, delete, order_by = id asc)]
    pub(super) lines: Vec<LineEdit>,
    #[loaded(insert, update, delete, order_by = slot asc)]
    pub(super) slots: Vec<SlotEdit>,
    #[loaded(insert, update, delete, order_by = kind asc, order_by = code asc)]
    pub(super) options: Vec<OptionEdit>,
    #[loaded(insert, update, delete, order_by = code asc)]
    pub(super) codes: Vec<CodeEdit>,
}

/// A cart alone: a flat model.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct CartNote {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) note: String,
}

/// A cart whose save keeps the lines its list lacks.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct KeepingCart {
    #[id]
    pub(super) id: i64,
    pub(super) note: String,
    #[loaded(insert, update, order_by = id asc)]
    pub(super) lines: Vec<LineEdit>,
}

/// A line's key, and the quantity a list can filter on.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartLine)]
pub struct LineKey {
    #[id]
    pub(super) id: i64,
    pub(super) qty: i32,
}

/// A cart that sees, and so deletes, only the lines with a quantity.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, update)]
pub struct StockedCart {
    #[id]
    pub(super) id: i64,
    pub(super) note: String,
    #[loaded(delete, filter = qty > 0, order_by = id asc)]
    pub(super) lines: Vec<LineKey>,
}

/// A line with its item, joined inner: a line without one is no `SoldLine`.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartLine)]
pub struct SoldLine {
    #[id]
    pub(super) id: i64,
    #[inner_join]
    item: ItemBrief,
}

/// A cart that sees, and so deletes, only the lines that sell an item.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, update)]
pub struct SoldCart {
    #[id]
    pub(super) id: i64,
    pub(super) note: String,
    #[loaded(delete, order_by = id asc)]
    pub(super) lines: Vec<SoldLine>,
}

pub(super) fn mark(id: impl Into<Option<i64>>, label: &str) -> MarkEdit {
    MarkEdit {
        id: id.into(),
        label: label.into(),
    }
}

pub(super) fn line(
    id: impl Into<Option<i64>>,
    sku: &str,
    qty: i32,
    marks: Vec<MarkEdit>,
) -> LineEdit {
    LineEdit {
        id: id.into(),
        sku: sku.into(),
        qty,
        marks,
    }
}

pub(super) fn slot(cart_id: i64, slot: i32, name: &str) -> SlotEdit {
    SlotEdit {
        cart_id,
        slot,
        name: name.into(),
    }
}

pub(super) fn option(cart_id: i64, kind: &str, code: &str, amount: i32) -> OptionEdit {
    OptionEdit {
        cart_id,
        kind: kind.into(),
        code: code.into(),
        amount,
    }
}

pub(super) fn code(code: &str, amount: i32) -> CodeEdit {
    CodeEdit {
        code: code.into(),
        amount,
    }
}

/// A cart not stored yet, with two marked lines, a slot, two options and a
/// code, which no other cart may hold.
pub(super) fn new_cart(own_code: &str) -> CartEdit {
    CartEdit {
        id: None,
        note: "first".into(),
        lines: vec![
            line(None, "bolt", 1, vec![mark(None, "urgent")]),
            line(None, "nut", 2, vec![mark(None, "a"), mark(None, "b")]),
        ],
        slots: vec![slot(0, 1, "gift")],
        options: vec![option(0, "colour", "red", 1), option(0, "size", "xl", 2)],
        codes: vec![code(own_code, 10)],
    }
}

/// Inserts `model` with the rows nested in it, and gives its key.
pub(super) async fn place<T, E, M>(e: &E, model: &M) -> i64
where
    T: Relation + CanInsert,
    E: Transactional,
    M: InsertValue<T, Insert = Write<i64, InsertOf<T, M>>>,
{
    insert::<T>()
        .values(model)
        .execute(e)
        .await
        .expect("inserts the model")
}

/// Saves `model`, a model with nested rows, over the stored one.
pub(super) async fn save<T, E, M>(e: &E, model: &M)
where
    T: Relation,
    E: Transactional,
    M: UpdateValue<T, Update = Write<(), UpdateOf<T, M>>>,
{
    update::<T>()
        .values(model)
        .execute(e)
        .await
        .expect("saves the model");
}

/// Inserts `cart` alone, and gives its key.
pub(super) async fn add<E: Transactional>(e: &E, cart: &CartNote) -> i64 {
    insert::<Cart>()
        .values(cart)
        .returning_id()
        .execute(e)
        .await
        .expect("inserts the cart")
}

/// The stored cart `id`, with its lists.
pub(super) async fn load<E: Executor>(e: &E, id: i64) -> CartEdit {
    select::<CartEdit>()
        .filter(|_| Cart::ID.eq(id))
        .one()
        .execute(e)
        .await
        .expect("the cart")
}

/// Inserts `cart` and reads it back.
pub(super) async fn stored<E: Transactional>(e: &E, cart: CartEdit) -> CartEdit {
    let id = place(e, &cart).await;

    load(e, id).await
}

/// Every row of every table a cart writes, those without a parent too.
#[derive(Debug, PartialEq)]
pub(super) struct Tables {
    pub(super) carts: Vec<CartNote>,
    pub(super) lines: Vec<CartLine>,
    pub(super) marks: Vec<CartMark>,
    slots: Vec<CartSlot>,
    options: Vec<CartOption>,
    codes: Vec<CartCode>,
}

pub(super) async fn tables<E: Executor>(e: &E) -> Tables {
    Tables {
        carts: select::<CartNote>()
            .order_by(|c| c.id.asc())
            .all()
            .execute(e)
            .await
            .expect("carts"),
        lines: lines(e).await,
        marks: select::<CartMark>()
            .order_by(CartMark::ID.asc())
            .all()
            .execute(e)
            .await
            .expect("marks"),
        slots: select::<CartSlot>()
            .order_by(CartSlot::CART_ID.asc())
            .order_by(CartSlot::SLOT.asc())
            .all()
            .execute(e)
            .await
            .expect("slots"),
        options: select::<CartOption>()
            .order_by(CartOption::CART_ID.asc())
            .order_by(CartOption::KIND.asc())
            .order_by(CartOption::CODE.asc())
            .all()
            .execute(e)
            .await
            .expect("options"),
        codes: select::<CartCode>()
            .order_by(CartCode::CODE.asc())
            .all()
            .execute(e)
            .await
            .expect("codes"),
    }
}

/// The lines of every cart, by id.
pub(super) async fn lines<E: Executor>(e: &E) -> Vec<CartLine> {
    select::<CartLine>()
        .order_by(CartLine::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("lines")
}

/// Asserts that the write failed because a listed row is not there to update.
pub(super) fn assert_not_found<T: Debug, E: ExecError>(written: Result<T, E>) {
    let error = result_error(written);

    assert!(
        matches!(error, ResultError::Write(WriteError::NotFound { .. })),
        "{error:?}"
    );
}

/// Asserts that the write failed on a key that another row holds.
pub(super) fn assert_unique_violation<T: Debug, E: ExecError>(written: Result<T, E>) {
    let error = written.expect_err("a taken key");

    assert_eq!(
        error.kind(),
        ErrorKind::Constraint(ConstraintKind::Unique),
        "{error}"
    );
}
