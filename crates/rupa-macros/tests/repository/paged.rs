//! `Paged<T>` from repository methods, static and injected: a page past the
//! end counts its rows with a second statement, on the transaction the
//! method runs on.

use std::sync::Arc;

use super::*;

#[repository]
pub trait PagedUsers {
    #[query(filter = active == true, order_by = id, page = $page)]
    fn active(&self, page: Page) -> Result<Paged<User>, AppError>;
}

#[repository]
pub trait AsyncPagedUsers: Send + Sync {
    #[query(filter = active == true, order_by = id, page = $page)]
    async fn active(&self, page: Page) -> Result<Paged<User>, AppError>;
}

fn dan() -> User {
    User {
        id: 4,
        email: "dan@x".into(),
        active: true,
    }
}

/// The ids and the total of a page.
fn ids(page: Paged<User>) -> (Vec<i64>, i64) {
    (page.items.iter().map(|u| u.id).collect(), page.total)
}

#[test]
fn a_repository_counts_a_page_past_the_end_inside_its_transaction() {
    let db = Arc::new(user_db());
    let users = PagedUsersRepo::new(Arc::clone(&db));
    let injected: Arc<dyn PagedUsers> = Arc::new(PagedUsersRepo::new(Arc::clone(&db)));
    let past_the_end = Page::new(2, 5);
    let tx = db.begin().expect("transaction opens");

    insert::<User>()
        .values(&dan())
        .affected()
        .execute(&tx)
        .expect("dan");

    assert_eq!(
        ids(users.tx(&tx).active(Page::first(2)).expect("a page")),
        (vec![1, 3], 3)
    );
    assert_eq!(
        ids(users.tx(&tx).active(past_the_end).expect("a page")),
        (vec![], 3)
    );
    assert_eq!(
        ids(injected.tx(&tx).active(past_the_end).expect("a page")),
        (vec![], 3)
    );

    tx.rollback().expect("rollback runs");
}

#[test]
fn an_async_repository_counts_a_page_past_the_end_inside_its_transaction() {
    let db = Arc::new(async_user_db());
    let users = AsyncPagedUsersRepo::new(Arc::clone(&db));
    let injected: Arc<dyn AsyncPagedUsers> = Arc::new(AsyncPagedUsersRepo::new(Arc::clone(&db)));
    let past_the_end = Page::new(2, 5);

    pollster::block_on(async {
        let tx = db.begin().await.expect("transaction opens");

        insert::<User>()
            .values(&dan())
            .affected()
            .execute(&tx)
            .await
            .expect("dan");

        let last = users
            .tx(&tx)
            .active(Page::number(2, 2))
            .await
            .expect("a page");
        let static_past = users.tx(&tx).active(past_the_end).await.expect("a page");
        let injected_past = injected.tx(&tx).active(past_the_end).await.expect("a page");

        assert_eq!(ids(last), (vec![4], 3));
        assert_eq!(ids(static_past), (vec![], 3));
        assert_eq!(ids(injected_past), (vec![], 3));

        tx.rollback().await.expect("rollback runs");
    });
}
