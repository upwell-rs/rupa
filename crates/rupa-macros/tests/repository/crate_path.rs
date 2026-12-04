//! `#[repository(crate = rupa::core)]`: repositories whose generated code
//! names `rupa-core` directly instead of the facade (#110).

use std::sync::Arc;

use rupa::core::{DatabaseError, DynRepository, Upserted};

use super::*;

/// A row whose derives name `rupa-core` directly too.
#[derive(Debug, Clone, PartialEq, Entity, Insertable, Updatable)]
#[rupa(crate = rupa::core)]
#[entity(
    table = "labels",
    unique_keys(name),
    get,
    insert,
    update_columns,
    delete
)]
pub struct Label {
    #[id]
    id: i64,
    name: String,
    color: String,
}

/// Every kind of method, synchronous.
#[repository(crate = rupa::core)]
pub trait Labels {
    #[query(get)]
    fn get(&self, id: i64) -> Result<Option<Label>, DatabaseError>;

    #[query(insert)]
    fn add(&self, label: &Label) -> Result<u64, DatabaseError>;

    #[query(update)]
    fn save(&self, label: &Label) -> Result<bool, DatabaseError>;

    #[query(delete, entity = Label)]
    fn remove(&self, id: i64) -> Result<bool, DatabaseError>;

    #[query(upsert, on = (name), update = color)]
    fn put(&self, label: &Label) -> Result<Upserted, DatabaseError>;

    #[query(filter = color == $color, order_by = id)]
    fn colored(&self, color: &str) -> Result<Vec<Label>, DatabaseError>;
}

/// An async, dyn-compatible repository.
#[repository(crate = rupa::core)]
pub trait AsyncLabels: Send + Sync {
    #[query(get)]
    async fn get(&self, id: i64) -> Result<Option<Label>, DatabaseError>;

    #[query(upsert, on = (name), update = color)]
    async fn put(&self, label: &Label) -> Result<Upserted, DatabaseError>;

    #[query(filter = color == $color, order_by = id)]
    async fn colored(&self, color: &str) -> Result<Vec<Label>, DatabaseError>;
}

/// An async repository used through its concrete type: unboxed futures.
#[repository(crate = rupa::core)]
pub trait StaticLabels {
    #[query(get)]
    async fn get(&self, id: i64) -> Result<Option<Label>, DatabaseError>;
}

fn label(id: i64, name: &str, color: &str) -> Label {
    Label {
        id,
        name: name.into(),
        color: color.into(),
    }
}

fn label_db() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Label>();

    db
}

#[test]
fn a_core_rooted_repository_reads_and_writes() {
    let db = label_db();
    let repo = LabelsRepo::new(&db);

    assert_eq!(repo.add(&label(1, "bug", "red")).expect("add runs"), 1);
    assert_eq!(
        repo.put(&label(2, "docs", "blue")).expect("put runs"),
        Upserted::Inserted
    );
    assert_eq!(
        repo.put(&label(3, "bug", "orange")).expect("put runs"),
        Upserted::Updated
    );
    assert!(repo.save(&label(2, "docs", "orange")).expect("save runs"));

    let bug = repo.get(1).expect("get runs");
    let orange = repo.colored("orange").expect("colored runs");

    assert_eq!(bug.map(|l| l.color), Some("orange".to_owned()));
    assert_eq!(orange.iter().map(|l| l.id).collect::<Vec<_>>(), [1, 2]);

    assert!(repo.remove(2).expect("remove runs"));
    assert!(!repo.remove(2).expect("remove runs"));
    assert_eq!(repo.get(2).expect("get runs"), None);
}

#[test]
fn a_core_rooted_repository_runs_in_transactions() {
    let db = label_db();
    let repo = LabelsRepo::new(&db);
    let injected: Arc<dyn Labels> = Arc::new(LabelsRepo::new(&db));

    let tx = repo.open_tx(None).expect("transaction opens");

    tx.add(&label(1, "bug", "red")).expect("add runs");
    tx.rollback().expect("rollback runs");
    assert_eq!(repo.get(1).expect("get runs"), None, "rolled back");

    let tx = db.begin().expect("transaction opens");

    injected
        .tx(&tx)
        .add(&label(1, "bug", "red"))
        .expect("add runs");
    tx.commit().expect("commit runs");
    assert!(injected.get(1).expect("get runs").is_some(), "committed");
}

#[test]
fn a_core_rooted_async_repository_awaits() {
    let db = Arc::new(label_db().into_async());
    let repo = <dyn AsyncLabels as DynRepository<_>>::over(Arc::clone(&db));
    let unboxed = StaticLabelsRepo::new(Arc::clone(&db));

    let put = pollster::block_on(repo.put(&label(1, "bug", "red"))).expect("put runs");
    let found = pollster::block_on(unboxed.get(1)).expect("get runs");
    let red = pollster::block_on(repo.colored("red")).expect("colored runs");

    assert_eq!(put, Upserted::Inserted);
    assert_eq!(found.map(|l| l.name), Some("bug".to_owned()));
    assert_eq!(red.iter().map(|l| l.id).collect::<Vec<_>>(), [1]);
}
