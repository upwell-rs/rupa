//! `#[query(insert)]` and `#[query(update)]` of models with nested rows, on
//! every form of a repository, and what the same methods return for flat
//! values.

#[path = "../support/joined_models.rs"]
mod joined_models;

use std::cell::Cell;
use std::marker::PhantomData;
use std::sync::Arc;

use rupa::core::error::WriteError;
use rupa::core::exec::{Engine, Immediate};
use rupa::core::ir::Statement;
use rupa::core::query::Expect;
use rupa::sync::{Executor, Transactional};
use rupa::{ExecError, Outcome, TxOptions};

use super::*;
use joined_models::{
    NewPointer, Order, OrderEdit, Pointer, Setting, SettingEdit, customer, database, load, names,
    order, stored,
};

/// Orders saved with the customers and reviewers they join, and flat values
/// written by the same options.
#[repository]
pub trait Orders {
    #[query(insert)]
    fn add(&self, order: &OrderEdit) -> Result<i64, rupa::DatabaseError>;

    #[query(insert)]
    fn count(&self, order: &OrderEdit) -> Result<u64, rupa::DatabaseError>;

    #[query(insert)]
    fn any(&self, order: OrderEdit) -> Result<bool, rupa::DatabaseError>;

    #[query(insert, returning)]
    fn create(&self, order: &OrderEdit) -> Result<OrderEdit, rupa::DatabaseError>;

    #[query(insert)]
    fn add_all(&self, orders: &[OrderEdit]) -> Result<Vec<i64>, rupa::DatabaseError>;

    #[query(insert)]
    fn count_all(&self, orders: Vec<OrderEdit>) -> Result<u64, rupa::DatabaseError>;

    #[query(insert, returning)]
    fn create_all(&self, orders: &[OrderEdit]) -> Result<Vec<OrderEdit>, rupa::DatabaseError>;

    #[query(update)]
    fn save(&self, order: &OrderEdit) -> Result<(), rupa::DatabaseError>;

    #[query(update, returning)]
    fn edit(&self, order: OrderEdit) -> Result<OrderEdit, rupa::DatabaseError>;

    #[query(insert)]
    fn set(&self, setting: &SettingEdit) -> Result<(String, String), rupa::DatabaseError>;

    #[query(insert, entity = Setting)]
    fn put(&self, setting: &SettingEdit) -> Result<bool, rupa::DatabaseError>;

    #[query(insert)]
    fn point_all(&self, pointers: &[NewPointer]) -> Result<Vec<i64>, rupa::DatabaseError>;

    #[query(insert, returning)]
    fn row(&self, order: &Order) -> Result<Order, rupa::DatabaseError>;
}

/// The same methods, async.
#[repository]
pub trait AsyncOrders: Send + Sync {
    #[query(insert)]
    async fn add(&self, order: &OrderEdit) -> Result<i64, rupa::DatabaseError>;

    #[query(insert)]
    async fn count(&self, order: &OrderEdit) -> Result<u64, rupa::DatabaseError>;

    #[query(insert)]
    async fn any(&self, order: OrderEdit) -> Result<bool, rupa::DatabaseError>;

    #[query(insert, returning)]
    async fn create(&self, order: &OrderEdit) -> Result<OrderEdit, rupa::DatabaseError>;

    #[query(insert)]
    async fn add_all(&self, orders: &[OrderEdit]) -> Result<Vec<i64>, rupa::DatabaseError>;

    #[query(insert)]
    async fn count_all(&self, orders: Vec<OrderEdit>) -> Result<u64, rupa::DatabaseError>;

    #[query(insert, returning)]
    async fn create_all(&self, orders: &[OrderEdit])
    -> Result<Vec<OrderEdit>, rupa::DatabaseError>;

    #[query(update)]
    async fn save(&self, order: &OrderEdit) -> Result<(), rupa::DatabaseError>;

    #[query(update, returning)]
    async fn edit(&self, order: OrderEdit) -> Result<OrderEdit, rupa::DatabaseError>;

    #[query(insert)]
    async fn set(&self, setting: &SettingEdit) -> Result<(String, String), rupa::DatabaseError>;

    #[query(insert, entity = Setting)]
    async fn put(&self, setting: &SettingEdit) -> Result<bool, rupa::DatabaseError>;

    #[query(insert)]
    async fn point_all(&self, pointers: &[NewPointer]) -> Result<Vec<i64>, rupa::DatabaseError>;

    #[query(insert, returning)]
    async fn row(&self, order: &Order) -> Result<Order, rupa::DatabaseError>;
}

/// A blocking connection that is `Send` but not `Sync`.
struct Unshared(MemoryDb, PhantomData<Cell<()>>);

impl Engine for Unshared {
    type Mode = Immediate;
}

impl Executor for Unshared {
    type Dialect = <MemoryDb as Executor>::Dialect;
    type Error = <MemoryDb as Executor>::Error;

    fn dialect(&self) -> &Self::Dialect {
        self.0.dialect()
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, Self::Error> {
        self.0.execute(statement, expect)
    }
}

impl Transactional for Unshared {
    type Tx<'t> = <MemoryDb as Transactional>::Tx<'t>;

    fn begin_with(&self, options: TxOptions) -> Result<Self::Tx<'_>, Self::Error> {
        self.0.begin_with(options)
    }
}

/// Why the write behind `error` was refused.
fn refusal(error: &rupa::DatabaseError) -> Option<&WriteError> {
    match error.result_error() {
        Some(rupa::ResultError::Write(error)) => Some(error),
        _ => None,
    }
}

fn setting(key: &str) -> SettingEdit {
    SettingEdit {
        stack: "main".into(),
        key: key.into(),
        value: "on".into(),
    }
}

/// Calls every method of `$orders`, a repository on an empty database, each
/// followed by `.$wait`.
macro_rules! writes {
    ($orders:expr $(, $wait:tt)?) => {{
        let orders = $orders;

        let id = orders.add(&order())$(.$wait)?.expect("inserts");
        let one = orders.count(&order())$(.$wait)?.expect("inserts");
        let any = orders.any(order())$(.$wait)?.expect("inserts");
        let created = orders.create(&order())$(.$wait)?.expect("inserts");

        assert_eq!((id, one, any), (1, 1, true));
        assert_eq!((created.id, created.customer.id), (Some(4), Some(4)));
        assert_eq!(created.customer.city.as_ref().expect("a city").id, Some(4));

        let pair = [order(), order()];
        let ids = orders.add_all(&pair)$(.$wait)?.expect("inserts");
        let none = orders.add_all(&[])$(.$wait)?.expect("nothing to insert");
        let two = orders.count_all(pair.to_vec())$(.$wait)?.expect("inserts");
        let both = orders.create_all(&pair)$(.$wait)?.expect("inserts");

        assert_eq!((ids, none, two), (vec![5, 6], vec![], 2));
        assert_eq!(
            both.iter().map(|order| order.id).collect::<Vec<_>>(),
            [Some(9), Some(10)]
        );

        let mut changed = created;

        changed.customer.name = "Ada L".into();
        orders.save(&changed)$(.$wait)?.expect("saves");
        changed.reviewer = Some(customer(None, "Grace"));

        let edited = orders.edit(changed.clone())$(.$wait)?.expect("saves");

        assert_eq!(edited.customer, changed.customer);
        assert_eq!(edited.reviewer, Some(customer(Some(11), "Grace")));

        let missing = OrderEdit {
            id: Some(99),
            ..edited
        };
        let unsaved = orders.save(&missing)$(.$wait)?.expect_err("no such order");
        let unread = orders.edit(missing)$(.$wait)?.expect_err("no such order");

        assert!(matches!(refusal(&unsaved), Some(WriteError::NotFound { .. })));
        assert!(matches!(refusal(&unread), Some(WriteError::NotFound { .. })));

        let key = orders.set(&setting("a"))$(.$wait)?.expect("inserts");
        let put = orders.put(&setting("b"))$(.$wait)?.expect("inserts");
        let flat = Order {
            id: 0,
            note: "flat".into(),
            customer_id: 1,
            reviewer_id: None,
            main_id: None,
        };
        let row = orders.row(&flat)$(.$wait)?.expect("inserts");

        assert_eq!((key, put), (("main".into(), "a".into()), true));
        assert_eq!(row, Order { id: 11, ..flat });
    }};
}

/// Two pointers with the same new setting, of which the second can't be
/// inserted.
fn clashing() -> [NewPointer; 2] {
    [setting("same"), setting("same")].map(|setting| NewPointer {
        setting: Some(setting),
    })
}

/// How many pointers and settings are stored.
fn pointed(db: &MemoryDb) -> (usize, usize) {
    let rows = |table| db.table_rows(table).map_or(0, |rows| rows.len());

    (rows(Pointer::TABLE), rows(Setting::TABLE))
}

#[test]
fn sync_repositories_write_nested_models() {
    let db = database();
    let shared: Arc<dyn Orders> = Arc::new(OrdersRepo::new(database()));

    writes!(OrdersRepo::new(&db));
    writes!(OrdersRepo::new(database()));
    writes!(shared);
}

#[test]
fn a_sync_repository_writes_a_nested_model_on_a_connection_that_is_not_sync() {
    let orders = OrdersRepo::new(Unshared(database(), PhantomData));

    let id = orders.add(&order()).expect("inserts");

    assert_eq!(id, 1);
}

#[test]
fn async_repositories_write_nested_models() {
    let db = database().into_async();
    let shared: Arc<dyn AsyncOrders> = Arc::new(AsyncOrdersRepo::new(database().into_async()));

    pollster::block_on(async {
        writes!(AsyncOrdersRepo::new(&db), await);
        writes!(AsyncOrdersRepo::new(database().into_async()), await);
        writes!(AsyncOrdersRepo::new(database()), await);
        writes!(shared, await);
    });
}

#[test]
fn an_injected_repository_writes_nested_models_on_a_borrowed_transaction() {
    let db = Arc::new(database());
    let orders: Arc<dyn Orders> = Arc::new(OrdersRepo::new(Arc::clone(&db)));
    let tx = db.begin().expect("transaction opens");

    writes!(orders.tx(&tx));
    tx.rollback().expect("rollback runs");

    assert_eq!(names(&db), Vec::<String>::new());
}

#[test]
fn an_injected_async_repository_writes_nested_models_on_a_borrowed_transaction() {
    let db = Arc::new(database().into_async());
    let orders: Arc<dyn AsyncOrders> = Arc::new(AsyncOrdersRepo::new(Arc::clone(&db)));

    pollster::block_on(async {
        let tx = db.begin().await.expect("transaction opens");

        writes!(orders.tx(&tx), await);
        tx.commit().await.expect("commit runs");

        let next = orders.add(&order()).await.expect("inserts");

        assert_eq!(next, 12, "after the eleven committed");
    });
}

#[test]
fn a_nested_write_joins_the_transaction_of_its_repository() {
    let (db, order) = stored();
    let orders = OrdersRepo::new(&db);
    let tx = orders.open_tx(None).expect("transaction opens");
    let mut renamed = order.clone();

    renamed.customer.name = "Ada L".into();

    tx.save(&renamed).expect("saves");
    tx.add(&joined_models::order()).expect("inserts");
    assert_eq!(tx.edit(renamed.clone()).expect("saves"), renamed);
    tx.rollback().expect("rollback runs");
    assert_eq!(load(&db), order, "rolled back");

    let tx = orders.open_tx(None).expect("transaction opens");

    tx.save(&renamed).expect("saves");
    tx.point_all(&clashing())
        .expect_err("the setting is stored");
    tx.commit().expect("commit runs");
    assert_eq!(load(&db), renamed);
    assert_eq!(pointed(&db), (0, 0), "the failed write undid only itself");
}

#[test]
fn a_nested_write_that_fails_leaves_nothing() {
    let db = database();
    let orders = OrdersRepo::new(&db);
    let awaited = AsyncOrdersRepo::new(&db);
    let (shared, awaited_shared): (&dyn Orders, &dyn AsyncOrders) = (&orders, &awaited);

    let errors = [
        orders.point_all(&clashing()),
        shared.tx(&&db).point_all(&clashing()),
        pollster::block_on(awaited.point_all(&clashing())),
        pollster::block_on(awaited_shared.tx(&&db).point_all(&clashing())),
    ];

    assert!(errors.iter().all(Result::is_err), "{errors:?}");
    assert_eq!(pointed(&db), (0, 0));
}

#[test]
fn only_inserts_of_flat_values_are_built_once() {
    let methods: Vec<_> = <dyn Orders>::__rupa_statics()
        .into_iter()
        .map(|(method, _)| method)
        .collect();

    assert_eq!(methods, ["put", "row"]);
    rupa::verify!(Orders, AsyncOrders; dialects = [rupa::Postgres, rupa::Sqlite]);
}
