//! A query with `#[loaded]` fields runs its statements in one read-only
//! snapshot outside a transaction, as a driver's connection runs it; inside
//! one it runs in the transaction; `snapshot = false` and `.snapshot(false)`
//! turn the snapshot off, the query's choice over the model's.

use std::sync::Mutex;

use rupa::core::exec::{Engine, Immediate, Outcome};
use rupa::core::ir::{Statement, TxStatement};
use rupa::core::lock::LockKey;
use rupa::core::query::{Expect, QueryResult};
use rupa::core::tx::TxSlot;
use rupa::prelude::*;
use rupa::sync::{Executor, Transaction, Transactional, Tx, TxConnection};
use rupa::{Memory, TxOptions};
use rupa_driver_memory::{MemoryDb, MemoryError};

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "users", insert)]
pub struct User {
    #[id]
    id: i64,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "posts", insert)]
pub struct Post {
    #[id]
    id: i64,
    #[column(references = User)]
    user_id: i64,
}

/// A user with their posts.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User)]
pub struct Author {
    id: i64,
    #[loaded]
    posts: Vec<Post>,
}

/// A user with their posts, read without a snapshot unless a query asks.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User, snapshot = false)]
pub struct Unsnapped {
    id: i64,
    #[loaded]
    posts: Vec<Post>,
}

#[query(order_by = id)]
fn authors() -> Vec<Author>;

#[query(order_by = id, snapshot = false)]
fn authors_unsnapped() -> Vec<Author>;

#[query(order_by = id)]
fn unsnapped() -> Vec<Unsnapped>;

#[query(order_by = id, snapshot = true)]
fn unsnapped_snapped() -> Vec<Unsnapped>;

/// A memory database that records the transaction-control statements sent
/// to it, and runs queries as a driver's connection does.
struct Recorder {
    db: MemoryDb,
    sent: Mutex<Vec<TxStatement>>,
}

impl Recorder {
    /// Two users, the first with two posts.
    fn seeded() -> Self {
        let mut db = MemoryDb::new();

        db.register::<User>();
        db.register::<Post>();
        insert::<User>()
            .values(&[1, 2].map(|id| User {
                id,
                name: format!("u{id}"),
            }))
            .affected()
            .execute(&db)
            .expect("users");
        insert::<Post>()
            .values(&[10, 11].map(|id| Post { id, user_id: 1 }))
            .affected()
            .execute(&db)
            .expect("posts");

        Self {
            db,
            sent: Mutex::new(Vec::new()),
        }
    }

    /// The control statements sent since the last call.
    fn take_sent(&self) -> Vec<TxStatement> {
        std::mem::take(&mut self.sent.lock().expect("unpoisoned"))
    }
}

impl Engine for Recorder {
    type Mode = Immediate;
}

impl Executor for Recorder {
    type Dialect = Memory;
    type Error = MemoryError;

    fn dialect(&self) -> &Memory {
        self.db.dialect()
    }

    fn execute(&self, statement: &Statement, expect: Expect) -> Result<Outcome, MemoryError> {
        self.db.execute(statement, expect)
    }

    fn run<R: QueryResult>(&self, query: Query<R>) -> Result<R, MemoryError> {
        rupa::sync::run_connection(self, query)
    }
}

impl TxConnection for Recorder {
    fn control(&self, statement: TxStatement) -> Result<(), MemoryError> {
        self.sent.lock().expect("unpoisoned").push(statement);
        self.db.control(statement)
    }

    fn defer_rollback(&self, depth: u32) {
        self.db.defer_rollback(depth);
    }

    fn defer_unlock(&self, key: LockKey) {
        self.db.defer_unlock(key);
    }

    fn poison(&self) {
        self.db.poison();
    }

    fn is_dirty(&self) -> bool {
        self.db.is_dirty()
    }

    fn clean(&self) -> Result<(), MemoryError> {
        self.db.clean()
    }

    fn slot(&self) -> &TxSlot {
        self.db.slot()
    }
}

impl Transactional for Recorder {
    type Tx<'t> = Tx<&'t Recorder>;

    fn begin_with(&self, options: TxOptions) -> Result<Tx<&Recorder>, MemoryError> {
        Tx::begin(self, options)
    }
}

fn author(id: i64, posts: &[i64]) -> Author {
    Author {
        id,
        posts: posts.iter().map(|&id| Post { id, user_id: 1 }).collect(),
    }
}

/// The control statements of a snapshot that read and committed.
fn snapshot() -> Vec<TxStatement> {
    vec![
        TxStatement::Begin(TxOptions::default().snapshot()),
        TxStatement::Commit,
    ]
}

#[test]
fn a_loading_query_reads_one_snapshot_outside_a_transaction() {
    let rec = Recorder::seeded();

    let rows = authors().execute(&rec).expect("authors");

    assert_eq!(rows, [author(1, &[10, 11]), author(2, &[])]);
    assert_eq!(rec.take_sent(), snapshot());
    assert!(!rec.slot().is_open(), "the snapshot ended");
}

#[test]
fn inside_a_transaction_it_runs_in_the_transaction() {
    let rec = Recorder::seeded();
    let tx = rec.begin().expect("begins");

    let rows = authors().execute(&tx).expect("authors");

    tx.commit().expect("commits");
    assert_eq!(rows, [author(1, &[10, 11]), author(2, &[])]);
    assert_eq!(
        rec.take_sent(),
        [
            TxStatement::Begin(TxOptions::default()),
            TxStatement::Commit
        ],
        "no snapshot of its own"
    );
}

#[test]
fn the_query_overrides_the_model() {
    let rec = Recorder::seeded();

    authors_unsnapped().execute(&rec).expect("authors");
    assert_eq!(rec.take_sent(), [], "#[query(snapshot = false)]");

    authors().snapshot(false).execute(&rec).expect("authors");
    assert_eq!(rec.take_sent(), [], ".snapshot(false)");

    unsnapped().execute(&rec).expect("users");
    assert_eq!(rec.take_sent(), [], "#[model(snapshot = false)]");

    unsnapped_snapped().execute(&rec).expect("users");
    assert_eq!(rec.take_sent(), snapshot(), "#[query(snapshot = true)]");

    unsnapped().snapshot(true).execute(&rec).expect("users");
    assert_eq!(rec.take_sent(), snapshot(), ".snapshot(true)");
}

#[test]
fn a_query_of_one_statement_opens_no_snapshot() {
    let rec = Recorder::seeded();

    select::<User>().all().execute(&rec).expect("users");
    select::<Author>().count().execute(&rec).expect("a count");
    select::<User>()
        .all()
        .snapshot(true)
        .execute(&rec)
        .expect("users");

    assert_eq!(rec.take_sent(), []);
}
