//! A repository over a pool whose methods take enums.

use rupa::prelude::*;
use rupa::{Database, DatabaseError};

use crate::enum_fixture::{Order, Size, Status, StatusNote, orders};

/// Orders by their status, prepared once per method.
#[repository]
pub trait Orders {
    #[query(filter = status == $status, order_by = id)]
    async fn with_status(&self, status: Status) -> Result<Vec<Order>, DatabaseError>;

    #[query(filter = previous == $previous && size == $size, order_by = id)]
    async fn after(&self, previous: &Status, size: Size) -> Result<Vec<Order>, DatabaseError>;

    #[query(filter = status in $statuses, order_by = id)]
    async fn among(&self, statuses: &[Status]) -> Result<Vec<Order>, DatabaseError>;

    #[query(get)]
    async fn note(&self, status: Status) -> Result<Option<StatusNote>, DatabaseError>;
}

/// A repository's prepared methods take an enum by value, by reference, in a
/// list and as an id, and run again with another one.
pub(super) async fn db_repository_takes_enums(db: &Database) {
    let repo = OrdersRepo::new(db.clone());
    let all = orders();

    insert::<Order>()
        .values(&all)
        .affected()
        .execute(db)
        .await
        .expect("enum labels bind");

    for order in &all {
        let found = repo.with_status(order.status).await.expect("by a status");

        assert_eq!(found, std::slice::from_ref(order));
    }

    let after = repo
        .after(&Status::InProgress, Size::Small)
        .await
        .expect("by two enums");
    let among = repo
        .among(&[Status::New, Status::Done])
        .await
        .expect("by a list");
    let note = repo.note(Status::New).await.expect("by an enum id");

    assert_eq!(after, all[2..3]);
    assert_eq!(among.iter().collect::<Vec<_>>(), [&all[0], &all[3]]);
    assert_eq!(note, None);
}
