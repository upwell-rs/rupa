//! Repository methods that write a model with nested rows, which choose by
//! the model's type, on every connection.

use rupa::{DatabaseError, repository};

use super::joined_models::order_as;
use super::*;

/// Orders, written with their buyers and payers.
#[repository]
pub trait WrittenOrders {
    #[query(insert)]
    async fn add(&self, order: &OrderEdit) -> Result<i64, DatabaseError>;

    #[query(insert)]
    async fn add_all(&self, orders: &[OrderEdit]) -> Result<Vec<i64>, DatabaseError>;

    #[query(insert, returning)]
    async fn create(&self, order: &OrderEdit) -> Result<OrderEdit, DatabaseError>;

    #[query(update)]
    async fn save(&self, order: &OrderEdit) -> Result<(), DatabaseError>;

    #[query(update, returning)]
    async fn edit(&self, order: &OrderEdit) -> Result<OrderEdit, DatabaseError>;
}

/// Each method writes every row and returns what it declares: ids, nothing
/// or the model as it is stored, on the repository and through `&dyn`.
pub async fn case_write_through_a_repository<E: Transactional>(e: &E) {
    let repo = WrittenOrdersRepo::new(e);
    let dynamic: &dyn WrittenOrders = &repo;
    let id = repo.add(&new_order()).await.expect("inserts the order");
    let ids = dynamic
        .add_all(&[new_order(), new_order()])
        .await
        .expect("inserts the orders");

    assert_eq!((id, ids), (1, vec![2, 3]));

    let mut order = dynamic
        .create(&new_order())
        .await
        .expect("inserts one more");

    assert_eq!((order.id, order.buyer.id), (Some(4), Some(4)));
    assert_eq!(order, order_as!(OrderEdit, e, 4));

    order.buyer.name = "Bea".into();
    repo.save(&order).await.expect("updates the order");

    assert_eq!(order, order_as!(OrderEdit, e, 4));

    order.note = "changed".into();

    assert_eq!(dynamic.edit(&order).await.expect("updates it"), order);
    assert_eq!(order, order_as!(OrderEdit, e, 4));

    order.id = Some(9);

    assert!(repo.save(&order).await.is_err(), "no order has this id");
}
