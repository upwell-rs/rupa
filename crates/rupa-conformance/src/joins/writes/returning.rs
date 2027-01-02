//! `.returning_model()`: a write that gives back the whole model as it is
//! stored after it, or keeps nothing.

use super::flat::note;
use super::joined_models::order_as;
use super::*;
use crate::nested_fixture::{Consignment, ConsignmentItem};

/// An order that is only there with a payer, whom it does not write.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartOrder, insert, update)]
pub struct SettledOrder {
    #[id]
    id: Option<i64>,
    note: String,
    payer_id: Option<i64>,
    #[inner_join(via = CartOrder::buyer, insert, update)]
    buyer: BuyerEdit,
    #[inner_join(via = CartOrder::payer)]
    payer: BuyerEdit,
}

/// A consignment with the revision the database gives it, and its items.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = Consignment, insert)]
pub struct RevisedConsignment {
    #[id]
    id: Option<i64>,
    label: String,
    revision: i32,
    #[loaded(insert, order_by = number desc)]
    items: Vec<NumberedItem>,
}

/// An item, whose `consignment_id` a save takes from the consignment.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = ConsignmentItem, insert(parent = consignment_id))]
pub struct NumberedItem {
    number: i64,
    name: String,
}

/// A code with the buyer it is for, of a cart it names itself.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCode, insert)]
pub struct BoughtCode {
    #[id]
    code: String,
    cart_id: i64,
    amount: i32,
    #[left_join(insert)]
    buyer: Option<BuyerEdit>,
}

/// Asserts that a model was written, and undone since its joins hide it.
fn assert_not_read_back<T: Debug, E: ExecError>(written: Result<T, E>) {
    let error = result_error(written);

    assert!(
        matches!(error, ResultError::Write(WriteError::NotReadBack { .. })),
        "{error:?}"
    );
}

/// An insert gives back the keys of every new row and what the database
/// made, with each list in the order the model reads it.
pub async fn case_write_returns_the_inserted_model<E: Transactional>(e: &E) {
    let cart = insert::<Cart>()
        .values(&new_cart("welcome"))
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the cart");

    assert_eq!((cart.id, cart.lines[1].marks[1].id), (Some(1), Some(3)));
    assert_eq!(cart, load(e, 1).await);

    let order = insert::<CartOrder>()
        .values(&new_order())
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the order");

    assert_eq!(
        order,
        OrderEdit {
            id: Some(1),
            buyer: buyer(1, "Ada", Some(address(1, "Lund"))),
            ..new_order()
        }
    );

    let item = |number, name: &str| NumberedItem {
        number,
        name: name.into(),
    };
    let new = RevisedConsignment {
        id: None,
        label: "a".into(),
        revision: 0,
        items: vec![item(1, "pen"), item(2, "ink")],
    };
    let made = insert::<Consignment>()
        .values(&new)
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the consignment");
    let stored = get::<Consignment>(&1)
        .execute(e)
        .await
        .expect("reads")
        .expect("the consignment");

    assert_ne!(made.revision, new.revision);
    assert_eq!(
        made,
        RevisedConsignment {
            id: Some(1),
            revision: stored.revision,
            items: vec![item(2, "ink"), item(1, "pen")],
            ..new
        }
    );
}

/// Several models come back in the order given, each with its own rows, and
/// none at all is no error.
pub async fn case_write_returns_the_inserted_models<E: Transactional>(e: &E) {
    let names = ["Cid", "Ada", "Bea"];
    let new = names.map(|name| OrderEdit {
        note: name.to_lowercase(),
        payer: Some(buyer(None, name, None)),
        ..new_order()
    });
    let stored = insert::<CartOrder>()
        .values(&new)
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the orders");

    assert_eq!(stored.len(), 3);

    for ((id, name), order) in (1..).zip(names).zip(stored) {
        assert_eq!(order.payer.as_ref().map(|p| p.name.as_str()), Some(name));
        assert_eq!(order, order_as!(OrderEdit, e, id));
    }

    let none = insert::<CartOrder>()
        .values(&Vec::<OrderEdit>::new())
        .returning_model()
        .execute(e)
        .await
        .expect("inserts nothing");

    assert_eq!(none, []);
}

/// Models keyed by text the application supplies are told apart by it.
pub async fn case_write_returns_models_by_supplied_keys<E: Transactional>(e: &E) {
    let id = add(e, &note("first")).await;
    let new = ["b", "a"].map(|code| BoughtCode {
        code: code.into(),
        cart_id: id,
        amount: 1,
        buyer: Some(buyer(None, code, None)),
    });
    let stored = insert::<CartCode>()
        .values(&new)
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the codes");

    assert_eq!(
        stored,
        [(1, "b"), (2, "a")].map(|(id, code)| BoughtCode {
            code: code.into(),
            cart_id: 1,
            amount: 1,
            buyer: Some(buyer(id, code, None)),
        })
    );
}

/// An update gives back the model after its last statement: with new rows in
/// its lists, and the joined row it refers to only then.
pub async fn case_write_returns_the_updated_model<E: Transactional>(e: &E) {
    let mut cart = stored(e, new_cart("welcome")).await;

    cart.lines.remove(0);
    cart.lines.push(line(None, "washer", 1, Vec::new()));
    cart.slots = vec![slot(0, 2, "card")];

    let saved = saved(e, &cart).await;

    cart.lines[1].id = Some(3);
    cart.slots = vec![slot(1, 2, "card")];

    assert_eq!(saved, cart);
    assert_eq!(load(e, 1).await, cart);

    let id = place(e, &new_order()).await;
    let changed = OrderEdit {
        id: Some(id),
        note: "changed".into(),
        buyer: buyer(None, "Bea", Some(address(None, "Kiruna"))),
        payer: Some(buyer(None, "Cid", None)),
    };
    let order = update::<CartOrder>()
        .values(&changed)
        .returning_model()
        .execute(e)
        .await
        .expect("saves the order");

    assert_eq!(
        order,
        OrderEdit {
            buyer: buyer(2, "Bea", Some(address(2, "Kiruna"))),
            payer: Some(buyer(3, "Cid", None)),
            ..changed.clone()
        }
    );

    let before = orders(e).await;
    let missing = OrderEdit {
        id: Some(99),
        ..changed
    };
    let written = update::<CartOrder>()
        .values(&missing)
        .returning_model()
        .execute(e)
        .await;

    assert_not_found(written);
    assert_eq!(orders(e).await, before);
}

/// Saves `cart`, and gives it back as it is stored then.
async fn saved<E: Transactional>(e: &E, cart: &CartEdit) -> CartEdit {
    update::<Cart>()
        .values(cart)
        .returning_model()
        .execute(e)
        .await
        .expect("saves the cart")
}

/// The rows a model joins or lists from its own table are read as they are
/// after every one of them is written, its own row among them.
pub async fn case_write_returns_a_model_of_one_table<E: Transactional>(e: &E) {
    let new = Branch {
        id: None,
        name: "bolts".into(),
        pinned_id: None,
        parent: Some(category(None, "hardware")),
        pinned: None,
        children: vec![category(None, "short")],
    };
    let mut branch = insert::<CartCategory>()
        .values(&new)
        .returning_model()
        .execute(e)
        .await
        .expect("inserts the branch");

    assert_eq!(
        branch,
        Branch {
            id: Some(2),
            parent: Some(category(1, "hardware")),
            children: vec![category(3, "short")],
            ..new
        }
    );

    branch.pinned_id = Some(2);
    branch.pinned = Some(category(2, "own"));
    branch.parent = Some(category(None, "tools"));

    let saved = update::<CartCategory>()
        .values(&branch)
        .returning_model()
        .execute(e)
        .await
        .expect("saves the branch");

    branch.name = "own".into();
    branch.parent = Some(category(4, "tools"));

    assert_eq!(saved, branch);
}

/// A model that its own joins hide can't be given back, so nothing of it is
/// kept, and an open transaction stays usable.
pub async fn case_write_returning_a_hidden_model_keeps_nothing<E: Transactional>(e: &E) {
    let hidden = SettledOrder {
        id: None,
        note: "unpaid".into(),
        payer_id: None,
        buyer: buyer(None, "Ada", None),
        payer: buyer(None, "ignored", None),
    };
    let shown = SettledOrder {
        payer_id: Some(1),
        ..hidden.clone()
    };

    seed_buyers(e).await;

    let before = orders(e).await;
    let written = insert::<CartOrder>()
        .values(&hidden)
        .returning_model()
        .execute(e)
        .await;

    assert_not_read_back(written);

    let written = insert::<CartOrder>()
        .values([&shown, &hidden])
        .returning_model()
        .execute(e)
        .await;

    assert_not_read_back(written);
    assert_eq!(orders(e).await, before);

    let tx = e.begin().await.expect("begins");
    let stored = insert::<CartOrder>()
        .values(&shown)
        .returning_model()
        .execute(&tx)
        .await
        .expect("inserts the order");

    assert_eq!(stored.payer, buyer(1, "Old", None));

    let unpaid = SettledOrder {
        payer_id: None,
        note: "undone".into(),
        ..stored.clone()
    };
    let written = update::<CartOrder>()
        .values(&unpaid)
        .returning_model()
        .execute(&tx)
        .await;

    assert_not_read_back(written);
    tx.commit().await.expect("commits");

    let id = stored.id.expect("a key");

    assert_eq!(order_as!(SettledOrder, e, id), stored);
}
