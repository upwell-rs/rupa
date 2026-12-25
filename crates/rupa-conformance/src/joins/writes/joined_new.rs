//! Joined rows without a key on an update: they are stored, and the model's
//! row refers to them from then on.

use super::joined_models::order_as;
use super::joined_self::{categories, row};
use super::*;

/// An order that is only updated, with a payer and nothing else to set.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartOrder, update)]
pub struct PaidOrder {
    #[id]
    id: i64,
    #[left_join(via = CartOrder::payer, insert, update)]
    payer: Option<BuyerEdit>,
}

/// A code with the buyer it is for, added if new.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCode, insert(parent = cart_id), update)]
pub struct GiftCode {
    #[id]
    code: String,
    amount: i32,
    #[left_join(insert, update)]
    buyer: Option<BuyerEdit>,
}

/// A code with the buyer it is for, who has to be stored.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCode, insert(parent = cart_id), update)]
pub struct HeldCode {
    #[id]
    code: String,
    amount: i32,
    buyer_id: Option<i64>,
    #[left_join(update)]
    buyer: Option<BuyerEdit>,
}

/// A cart with its codes, each with a new buyer or a stored one.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct GiftCart {
    #[id]
    id: Option<i64>,
    note: String,
    #[loaded(insert, update, order_by = code asc)]
    codes: Vec<GiftCode>,
}

/// A cart with its codes, each with a stored buyer.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Cart, insert, update)]
pub struct HeldCart {
    #[id]
    id: Option<i64>,
    note: String,
    #[loaded(insert, update, order_by = code asc)]
    codes: Vec<HeldCode>,
}

/// A category that says itself which one it is under.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCategory, insert, update)]
pub struct PlacedCategory {
    #[id]
    id: Option<i64>,
    name: String,
    parent_id: Option<i64>,
}

/// A category that pins one of those under it.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCategory, update)]
pub struct PinningCategory {
    #[id]
    id: i64,
    #[left_join(via = CartCategory::pinned, insert, update)]
    pinned: Option<PlacedCategory>,
    #[loaded(via = CartCategory::parent, update, delete, order_by = id asc)]
    children: Vec<CategoryLeaf>,
}

/// New buyers, one with a new address of its own, replace the ones an order
/// refers to, which stay stored. Another save finds the new ones.
pub async fn case_write_joined_new_row_on_update<E: Transactional>(e: &E) {
    seed_buyers(e).await;

    let id = place(e, &new_order()).await;
    let replaced = OrderEdit {
        id: Some(id),
        note: "changed".into(),
        buyer: buyer(None, "Bea", Some(address(None, "Kiruna"))),
        payer: Some(buyer(None, "Cid", None)),
    };

    save(e, &replaced).await;

    let stored = orders(e).await;

    assert_eq!(stored.orders, [order_row(id, "changed", 3, Some(4))]);
    assert_eq!(
        stored.buyers,
        [
            buyer_row(1, "Old", None),
            buyer_row(2, "Ada", Some(3)),
            buyer_row(3, "Bea", Some(4)),
            buyer_row(4, "Cid", None),
        ]
    );
    assert_eq!(stored.addresses.len(), 4);

    let mut read = order_as!(OrderEdit, e, id);

    read.payer = Some(buyer(4, "Dan", Some(address(None, "Malmö"))));

    save(e, &read).await;

    let stored = orders(e).await;

    assert_eq!(stored.orders, [order_row(id, "changed", 3, Some(4))]);
    assert_eq!(stored.buyers[3], buyer_row(4, "Dan", Some(5)));
    assert_eq!(stored.addresses[4], address_row(5, "Malmö"));
}

/// Nothing is added for an order that is not stored, also when the order has
/// nothing of its own to set.
pub async fn case_write_joined_new_row_needs_the_updated_one<E: Transactional>(e: &E) {
    seed_buyers(e).await;

    let id = place(e, &new_order()).await;
    let before = orders(e).await;
    let payer = Some(buyer(None, "Cid", None));
    let noted = OrderEdit {
        id: Some(99),
        payer: payer.clone(),
        ..new_order()
    };
    let paid = PaidOrder { id: 99, payer };

    assert_not_found(update::<CartOrder>().one(&noted).execute(e).await);
    assert_not_found(update::<CartOrder>().one(&paid).execute(e).await);
    assert_eq!(orders(e).await, before);

    save(e, &PaidOrder { id, ..paid }).await;

    let stored = orders(e).await;

    assert_eq!(stored.orders, [order_row(id, "first", 2, Some(3))]);
    assert_eq!(stored.buyers[2..], [buyer_row(3, "Cid", None)]);
}

/// A listed row keyed by the application is updated or inserted, whichever it
/// needs, and adds its new joined row once either way.
pub async fn case_write_joined_new_row_of_a_listed_row<E: Transactional>(e: &E) {
    let gift = |code: &str, name| GiftCode {
        code: code.into(),
        amount: 1,
        buyer: Some(buyer(None, name, None)),
    };
    let mut cart = GiftCart {
        id: None,
        note: "first".into(),
        codes: vec![gift("a", "Ada")],
    };
    let id = insert::<Cart>()
        .value(&cart)
        .execute(e)
        .await
        .expect("inserts the cart");

    cart.id = Some(id);
    cart.codes = vec![gift("a", "Bea"), gift("b", "Cid")];

    save(e, &cart).await;

    let stored = (code_buyers(e).await, orders(e).await.buyers);

    assert_eq!(
        stored,
        (
            vec![("a".into(), Some(2)), ("b".into(), Some(3))],
            vec![
                buyer_row(1, "Ada", None),
                buyer_row(2, "Bea", None),
                buyer_row(3, "Cid", None),
            ]
        )
    );

    cart.id = Some(99);

    assert_not_found(update::<Cart>().one(&cart).execute(e).await);
    assert_eq!((code_buyers(e).await, orders(e).await.buyers), stored);
}

/// `update` alone adds no joined row. When only the save can tell that the
/// row which joins it is stored, it fails half way, and all of it is undone.
pub async fn case_write_joined_new_row_only_updated<E: Transactional>(e: &E) {
    let held = |code: &str, buyer| HeldCode {
        code: code.into(),
        amount: 1,
        buyer_id: None,
        buyer,
    };
    let mut cart = HeldCart {
        id: None,
        note: "first".into(),
        codes: vec![held("a", None)],
    };
    let id = insert::<Cart>()
        .value(&cart)
        .execute(e)
        .await
        .expect("inserts the cart");

    cart.id = Some(id);

    let refused = HeldCart {
        note: "changed".into(),
        codes: vec![held("0", None), held("a", Some(buyer(None, "Ada", None)))],
        ..cart.clone()
    };
    let error = result_error(update::<Cart>().one(&refused).execute(e).await);

    assert!(
        matches!(error, ResultError::Write(WriteError::NoKey { table }) if table == CartBuyer::TABLE),
        "{error:?}"
    );

    let stored = select::<HeldCart>().one().execute(e).await;

    assert_eq!(stored.expect("the cart"), cart);
    assert_eq!(orders(e).await.buyers, []);
}

/// A new row of the model's own table is added above it.
pub async fn case_write_joined_new_row_of_the_same_table<E: Transactional>(e: &E) {
    let id = add_category(e, "bolts", None).await;
    let under = CategoryEdit {
        id: Some(id),
        name: "screws".into(),
        parent: Some(category(None, "hardware")),
    };

    save(e, &under).await;

    assert_eq!(
        categories(e).await,
        [
            row(1, "screws", Some(2), None),
            row(2, "hardware", None, None)
        ]
    );
}

/// `delete` on a list keeps the joined row that the same save added. The one
/// it replaces is a row like any other to the list: kept if listed, and else
/// deleted.
pub async fn case_write_joined_new_row_beside_a_list<E: Transactional>(e: &E) {
    let id = add_category(e, "bolts", None).await;
    let listed = add_category(e, "short", Some(id)).await;
    let pinning = |name: &str| PinningCategory {
        id,
        pinned: Some(PlacedCategory {
            id: None,
            name: name.into(),
            parent_id: Some(id),
        }),
        children: vec![category(listed, "listed")],
    };

    save(e, &pinning("wide")).await;

    let kept = row(listed, "listed", Some(id), None);

    assert_eq!(
        categories(e).await,
        [
            row(id, "bolts", None, Some(3)),
            kept.clone(),
            row(3, "wide", Some(id), None),
        ]
    );

    save(e, &pinning("long")).await;

    assert_eq!(
        categories(e).await,
        [
            row(id, "bolts", None, Some(4)),
            kept,
            row(4, "long", Some(id), None),
        ]
    );
}

async fn add_category<E: Transactional>(e: &E, name: &str, parent_id: Option<i64>) -> i64 {
    insert::<CartCategory>()
        .value(&PlacedCategory {
            id: None,
            name: name.into(),
            parent_id,
        })
        .returning_id()
        .execute(e)
        .await
        .expect("inserts the category")
}

/// Each stored code, and the buyer it is for.
async fn code_buyers<E: Executor>(e: &E) -> Vec<(String, Option<i64>)> {
    select::<CartCode>()
        .order_by(CartCode::CODE.asc())
        .all()
        .execute(e)
        .await
        .expect("codes")
        .into_iter()
        .map(|code| (code.code, code.buyer_id))
        .collect()
}
