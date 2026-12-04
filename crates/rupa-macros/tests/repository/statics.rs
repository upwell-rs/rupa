//! Statements built once: a method whose statement doesn't depend on its
//! values builds it on its first call, and each call binds its own values.

use rupa::core::ir::{Binding, Slot};

use super::*;

/// [`User`] with a lookup by id.
#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "accounts", get, insert)]
pub struct Account {
    #[id]
    id: i64,
    email: String,
    active: bool,
}

/// A sync database holding [`users`] and the same rows as [`Account`]s.
fn account_db() -> MemoryDb {
    let mut db = user_db();
    let accounts = users().into_iter().map(|user| Account {
        id: user.id,
        email: user.email,
        active: user.active,
    });

    db.register::<Account>();
    insert::<Account>()
        .values(&accounts.collect::<Vec<_>>())
        .affected()
        .execute(&db)
        .expect("accounts inserted");

    db
}

#[repository]
pub trait Lookups {
    #[query(get)]
    fn by_id(&self, id: i64) -> Result<Option<Account>, rupa::DatabaseError>;

    #[query(filter = email == $email && active == true)]
    fn active_by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;

    #[query(filter = active == $active && id > $after, order_by = id)]
    fn active_after(&self, active: bool, after: i64) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(sql = "SELECT id, email, active FROM users WHERE email = $email")]
    fn raw_by_email(&self, email: String) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(filter = active == $active, order_by = id, limit = $n)]
    fn first_active(&self, active: bool, n: u64) -> Result<Vec<User>, rupa::DatabaseError>;

    #[query(filter = id in $ids, order_by = id)]
    fn among(&self, ids: &[i64]) -> Result<Vec<User>, rupa::DatabaseError>;
}

/// The same lookups, async and dyn-compatible.
#[repository]
pub trait AsyncLookups: Send + Sync {
    #[query(get)]
    async fn by_id(&self, id: i64) -> Result<Option<Account>, rupa::DatabaseError>;

    #[query(filter = email == $email && active == true)]
    async fn active_by_email(&self, email: &str) -> Result<Option<User>, rupa::DatabaseError>;
}

fn emails(users: &[User]) -> Vec<&str> {
    users.iter().map(|user| user.email.as_str()).collect()
}

#[test]
fn each_call_binds_its_own_values() {
    let db = account_db();
    let repo = LookupsRepo::new(&db);

    let first = repo.by_id(1).expect("get runs");
    let third = repo.by_id(3).expect("get runs");
    let missing = repo.by_id(9).expect("get runs");
    let ada = repo.active_by_email("ada@x").expect("select runs");
    let bob = repo.active_by_email("bob@x").expect("select runs");
    let after_one = repo.active_after(true, 1).expect("select runs");
    let inactive = repo.active_after(false, 0).expect("select runs");

    assert_eq!(first.map(|user| user.email), Some("ada@x".to_owned()));
    assert_eq!(third.map(|user| user.email), Some("cy@x".to_owned()));
    assert_eq!(missing, None);
    assert_eq!(ada.map(|user| user.id), Some(1));
    assert_eq!(bob, None, "bob is inactive");
    assert_eq!(emails(&after_one), ["cy@x"]);
    assert_eq!(emails(&inactive), ["bob@x"]);
}

#[test]
fn raw_sql_binds_its_params_by_slot() {
    let db = account_db();
    let repo = LookupsRepo::new(&db);
    let statics = <dyn Lookups>::__rupa_statics();
    let (_, raw) = statics
        .iter()
        .find(|(method, _)| *method == "raw_by_email")
        .expect("raw_by_email is built once");
    let prepared =
        rupa_sql::prepare(raw.statement().expect("builds"), &rupa::Postgres).expect("renders");

    let refused = repo.raw_by_email("bob@x".to_owned());

    assert_eq!(
        &**prepared.sql(),
        "SELECT id, email, active FROM users WHERE email = $1"
    );
    assert_eq!(prepared.bindings(), [Binding::Slot(Slot(0))]);
    assert!(refused.is_err(), "the memory backend runs no raw SQL");
}

#[test]
fn statements_shaped_by_their_values_are_built_per_call() {
    let db = account_db();
    let repo = LookupsRepo::new(&db);

    let one = repo.first_active(true, 1).expect("select runs");
    let two = repo.first_active(true, 2).expect("select runs");
    let among = repo.among(&[2, 3]).expect("select runs");

    assert_eq!(emails(&one), ["ada@x"]);
    assert_eq!(emails(&two), ["ada@x", "cy@x"]);
    assert_eq!(emails(&among), ["bob@x", "cy@x"]);
}

#[test]
fn only_statements_independent_of_their_values_are_listed() {
    let statics = <dyn Lookups>::__rupa_statics();
    let slots = statics
        .iter()
        .map(|(method, statement)| {
            let statement = statement.statement().expect("builds");

            (*method, statement.slot_count())
        })
        .collect::<Vec<_>>();

    assert_eq!(
        slots,
        [
            ("by_id", 1),
            ("active_by_email", 1),
            ("active_after", 2),
            ("raw_by_email", 1),
        ]
    );
}

#[test]
fn async_methods_bind_their_values_on_every_path() {
    let db = account_db().into_async();
    let concrete = AsyncLookupsRepo::new(&db);
    let shared: &dyn AsyncLookups = &concrete;

    let inherent = pollster::block_on(concrete.by_id(2)).expect("get runs");
    let boxed = pollster::block_on(shared.by_id(3)).expect("get runs");
    let by_email = pollster::block_on(shared.active_by_email("cy@x")).expect("select runs");

    assert_eq!(inherent.map(|user| user.id), Some(2));
    assert_eq!(boxed.map(|user| user.id), Some(3));
    assert_eq!(by_email.map(|user| user.id), Some(3));
}

#[test]
fn a_borrowed_connection_runs_the_same_statements() {
    let db = account_db();
    let repo: &dyn Lookups = &LookupsRepo::new(&db);
    let tx = db.begin().expect("begins");

    let found = repo.tx(&tx).by_id(2).expect("get runs");
    let filtered = repo.tx(&tx).active_by_email("ada@x").expect("select runs");

    tx.rollback().expect("rolls back");

    assert_eq!(found.map(|user| user.id), Some(2));
    assert_eq!(filtered.map(|user| user.id), Some(1));
}

#[test]
fn a_borrowed_async_connection_runs_the_same_statements() {
    let db = account_db().into_async();
    let repo: &dyn AsyncLookups = &AsyncLookupsRepo::new(&db);

    pollster::block_on(async {
        let tx = db.begin().await.expect("begins");
        let found = repo.tx(&tx).by_id(2).await.expect("get runs");
        let filtered = repo
            .tx(&tx)
            .active_by_email("ada@x")
            .await
            .expect("select runs");

        tx.rollback().await.expect("rolls back");

        assert_eq!(found.map(|user| user.id), Some(2));
        assert_eq!(filtered.map(|user| user.id), Some(1));
    });
}

#[test]
fn verify_renders_every_statement_for_every_dialect() {
    rupa::verify!(Lookups, AsyncLookups);
}
