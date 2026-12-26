//! The models the joined write cases save, and what their tables hold after.

use super::*;

/// An address, joined by a buyer.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartAddress, insert, update)]
pub struct AddressEdit {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) city: String,
}

/// A buyer, written with the address it may have.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartBuyer, insert, update)]
pub struct BuyerEdit {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) name: String,
    #[left_join(insert, update)]
    pub(super) address: Option<AddressEdit>,
}

/// An order written with both buyers it joins, and without the columns that
/// refer to them.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartOrder, insert, update)]
pub struct OrderEdit {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) note: String,
    #[inner_join(via = CartOrder::buyer, insert, update)]
    pub(super) buyer: BuyerEdit,
    #[left_join(via = CartOrder::payer, insert, update)]
    pub(super) payer: Option<BuyerEdit>,
}

/// An order that holds which buyers it refers to, and changes them.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartOrder, insert, update)]
pub struct RoutedOrder {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) note: String,
    pub(super) buyer_id: i64,
    pub(super) payer_id: Option<i64>,
    #[inner_join(via = CartOrder::buyer, update)]
    pub(super) buyer: BuyerEdit,
    #[left_join(via = CartOrder::payer, update)]
    pub(super) payer: Option<BuyerEdit>,
}

/// An order with a new buyer, whose payer is a plain column.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartOrder, insert)]
pub struct BilledOrder {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) note: String,
    #[inner_join(via = CartOrder::buyer, insert)]
    pub(super) buyer: BuyerEdit,
    pub(super) payer_id: Option<i64>,
}

/// An order with a slot, which the application keys by two columns.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartOrder, insert, update)]
pub struct SeatedOrder {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) note: String,
    pub(super) buyer_id: i64,
    #[left_join(insert, update)]
    pub(super) seat: Option<SlotEdit>,
}

/// A category alone.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCategory, insert, update)]
pub struct CategoryLeaf {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) name: String,
}

/// A category with the one above it.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCategory, insert, update)]
pub struct CategoryEdit {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) name: String,
    #[left_join(via = CartCategory::parent, insert, update)]
    pub(super) parent: Option<CategoryLeaf>,
}

/// A category with the one above it, the one it pins and those under it.
#[derive(Debug, Clone, PartialEq, rupa::Model)]
#[model(entity = CartCategory, insert, update)]
pub struct Branch {
    #[id]
    pub(super) id: Option<i64>,
    pub(super) name: String,
    pub(super) pinned_id: Option<i64>,
    #[left_join(via = CartCategory::parent, insert, update)]
    pub(super) parent: Option<CategoryLeaf>,
    #[left_join(via = CartCategory::pinned, update)]
    pub(super) pinned: Option<CategoryLeaf>,
    #[loaded(via = CartCategory::parent, insert, update, delete, order_by = id asc)]
    pub(super) children: Vec<CategoryLeaf>,
}

pub(super) fn address(id: impl Into<Option<i64>>, city: &str) -> AddressEdit {
    AddressEdit {
        id: id.into(),
        city: city.into(),
    }
}

pub(super) fn buyer(
    id: impl Into<Option<i64>>,
    name: &str,
    address: Option<AddressEdit>,
) -> BuyerEdit {
    BuyerEdit {
        id: id.into(),
        name: name.into(),
        address,
    }
}

/// An order not stored yet, of a new buyer in a city, without a payer.
pub(super) fn new_order() -> OrderEdit {
    OrderEdit {
        id: None,
        note: "first".into(),
        buyer: buyer(None, "Ada", Some(address(None, "Lund"))),
        payer: None,
    }
}

pub(super) fn category(id: impl Into<Option<i64>>, name: &str) -> CategoryLeaf {
    CategoryLeaf {
        id: id.into(),
        name: name.into(),
    }
}

/// Stores two addresses and a buyer that no order refers to, so the keys of
/// the tables differ from each other.
pub(super) async fn seed_buyers<E: Transactional>(e: &E) {
    for city in ["Umeå", "Visby"] {
        insert::<CartAddress>()
            .value(&address(None, city))
            .affected()
            .execute(e)
            .await
            .expect("inserts an address");
    }

    insert::<CartBuyer>()
        .value(&buyer(None, "Old", None))
        .affected()
        .execute(e)
        .await
        .expect("inserts a buyer");
}

/// Inserts `model` with the rows nested in it, and gives its key.
pub(super) async fn place<T, E, M>(e: &E, model: &M) -> i64
where
    T: Relation + CanInsert,
    E: Transactional,
    M: InsertValue<T, Insert = Write<i64, InsertOf<T, M>>>,
{
    insert::<T>()
        .value(model)
        .execute(e)
        .await
        .expect("inserts the model")
}

/// The stored order `$id`, read as the model `$model`.
macro_rules! order_as {
    ($model:ty, $e:expr, $id:expr) => {
        select::<$model>()
            .filter(|_| CartOrder::ID.eq($id))
            .one()
            .execute($e)
            .await
            .expect("the order")
    };
}

pub(super) use order_as;

/// Every row of the tables an order writes.
#[derive(Debug, PartialEq)]
pub(super) struct Orders {
    pub(super) orders: Vec<CartOrder>,
    pub(super) buyers: Vec<CartBuyer>,
    pub(super) addresses: Vec<CartAddress>,
}

pub(super) async fn orders<E: Executor>(e: &E) -> Orders {
    Orders {
        orders: select::<CartOrder>()
            .order_by(CartOrder::ID.asc())
            .all()
            .execute(e)
            .await
            .expect("orders"),
        buyers: select::<CartBuyer>()
            .order_by(CartBuyer::ID.asc())
            .all()
            .execute(e)
            .await
            .expect("buyers"),
        addresses: select::<CartAddress>()
            .order_by(CartAddress::ID.asc())
            .all()
            .execute(e)
            .await
            .expect("addresses"),
    }
}

pub(super) fn order_row(id: i64, note: &str, buyer_id: i64, payer_id: Option<i64>) -> CartOrder {
    CartOrder {
        id,
        note: note.into(),
        buyer_id,
        payer_id,
        seat_cart: None,
        seat_slot: None,
    }
}

pub(super) fn buyer_row(id: i64, name: &str, address_id: Option<i64>) -> CartBuyer {
    CartBuyer {
        id,
        name: name.into(),
        address_id,
    }
}

pub(super) fn address_row(id: i64, city: &str) -> CartAddress {
    CartAddress {
        id,
        city: city.into(),
    }
}

/// Asserts that the write failed on a joined row the model's own row does not
/// refer to.
pub(super) fn assert_not_linked<T: Debug, E: ExecError>(written: Result<T, E>) {
    let error = result_error(written);

    assert!(
        matches!(error, ResultError::Write(WriteError::NotLinked { .. })),
        "{error:?}"
    );
}
