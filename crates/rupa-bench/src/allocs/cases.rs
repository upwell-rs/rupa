//! The cases that need no server: building, rendering, decoding, the SQLite
//! pool and repositories, and the memory backend.

use std::future::Future;
use std::hint::black_box;
use std::pin::pin;
use std::sync::Arc;
use std::task::{Context, Poll, Waker};

use rupa::asynchronous::Blocking;
use rupa::core::{FromRow, Sqlite, Value};
use rupa::prelude::*;
use rupa::sql::RenderCache;
use rupa::sync::Pool as _;
use rupa::{Database, PoolConfig};
use rupa_driver_memory::MemoryDb;
use rupa_driver_rusqlite::{SqliteExecutor, SqliteManager, SqlitePool, SqliteTarget};

use super::counter::{Measured, measure};
use super::model::{
    AsyncMembers, AsyncMembersRepo, HANDLES_SQLITE_DDL, Handle, Handles, HandlesRepo, MEMBERS,
    MEMBERS_SQLITE_DDL, Member, Members, MembersRepo, NOTES_SQLITE_DDL, NickPatch, Note,
    SEATS_SQLITE_DDL, Seat, StaticMembersRepo, Writes, WritesRepo, handle_name, handles,
    member_fields, members, seats,
};

/// One measured operation and its state.
pub struct Case {
    /// The row name in the table, e.g. `sqlite/repo_by_id`.
    pub name: &'static str,
    /// The allocations per call measured in upwell-rs/rupa#37 on Rust 1.99,
    /// where the issue lists this case.
    pub baseline: Option<u64>,
    call: Box<dyn FnMut()>,
}

impl Case {
    /// A case running `call` once per measured call.
    pub fn new(name: &'static str, baseline: Option<u64>, call: impl FnMut() + 'static) -> Self {
        Self {
            name,
            baseline,
            call: Box::new(call),
        }
    }

    /// Counts `calls` warm calls, after `warmup` unmeasured ones.
    pub fn measure(&mut self, warmup: usize, calls: usize) -> Measured {
        measure(warmup, calls, &mut self.call)
    }
}

/// Polls `future` once, for connections that never wait (SQLite through
/// `Blocking`, the memory backend). Unlike `pollster::block_on`, this
/// allocates nothing itself, so a count is the library's alone.
pub fn ready<F: Future>(future: F) -> F::Output {
    let mut future = pin!(future);
    let mut context = Context::from_waker(Waker::noop());
    let Poll::Ready(out) = future.as_mut().poll(&mut context) else {
        panic!("a future on a connection that never waits was pending");
    };

    out
}

/// Ids `1..=MEMBERS` in a fixed order, so every run looks up the same rows.
pub fn ids() -> impl FnMut() -> i64 {
    let mut id = 0;

    move || {
        id = id % MEMBERS + 1;

        id
    }
}

/// The seeded members' emails and nicks, built once and lent out in [`ids`]
/// order, so the caller allocates nothing per lookup.
pub struct Lookups {
    fields: Vec<(String, String)>,
    next: usize,
}

impl Lookups {
    /// Every seeded member's fields.
    pub fn new() -> Self {
        Self {
            fields: (1..=MEMBERS).map(member_fields).collect(),
            next: 0,
        }
    }

    /// The next member's email and nick.
    pub fn next_pair(&mut self) -> (&str, &str) {
        let (email, nick) = &self.fields[self.next];

        self.next = (self.next + 1) % self.fields.len();

        (email, nick)
    }
}

impl Default for Lookups {
    fn default() -> Self {
        Self::new()
    }
}

/// Runs the statements of `ddl` on `exec`.
fn create_tables(exec: &mut SqliteExecutor, ddl: &str) {
    exec.connection()
        .execute_batch(ddl)
        .expect("tables created");
}

/// An in-memory SQLite database with the tables of `ddl`.
pub fn database(ddl: &str) -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("SQLite opens");

    create_tables(&mut exec, ddl);

    exec
}

/// Inserts [`members`] into their table.
pub fn seed_members(exec: &SqliteExecutor) {
    insert::<Member>()
        .values(&members())
        .affected()
        .execute(exec)
        .expect("members seeded");
}

fn seed(exec: &mut SqliteExecutor) {
    create_tables(exec, MEMBERS_SQLITE_DDL);
    create_tables(exec, HANDLES_SQLITE_DDL);
    seed_members(exec);
    insert::<Handle>()
        .values(&handles())
        .affected()
        .execute(exec)
        .expect("handles seeded");
    create_tables(exec, SEATS_SQLITE_DDL);
    insert::<Seat>()
        .values(&seats())
        .affected()
        .execute(exec)
        .expect("seats seeded");
}

/// An in-memory SQLite database seeded as [`seeded_pool`] is.
fn seeded_executor() -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("SQLite opens");

    seed(&mut exec);

    exec
}

/// An in-memory SQLite pool (one connection) with the seeded members.
pub fn seeded_pool() -> SqlitePool {
    let manager = SqliteManager::new(SqliteTarget::Memory);
    let pool = SqlitePool::new(manager, &PoolConfig::default()).expect("pool opens");

    seed(&mut pool.get().expect("connection checked out"));

    pool
}

fn email_and_nick(email: &str, nick: &str) -> Query<Option<Member>> {
    select::<Member>()
        .filter(Member::EMAIL.eq(email).and(Member::NICK.eq(nick)))
        .optional()
}

/// Building and rendering queries, and decoding a row: no connection.
pub fn sans_io() -> Vec<Case> {
    let (email, nick) = member_fields(42);
    let get_query = get::<Member>(&42);
    let filter_query = email_and_nick(&email, &nick);
    let (cached_get, cached_filter) = (get::<Member>(&42), email_and_nick(&email, &nick));
    let cache = Arc::new(RenderCache::default());
    let filter_cache = Arc::clone(&cache);
    let (row_email, row_nick) = member_fields(42);
    let row = vec![
        Value::I64(42),
        Value::Text(row_email),
        Value::Text(row_nick),
    ];

    vec![
        Case::new("build/get_by_id", Some(3), || {
            black_box(get::<Member>(black_box(&42)));
        }),
        Case::new("build/get_by_str_id", None, || {
            black_box(get::<Handle>(black_box("handle42")));
        }),
        Case::new("build/get_by_string_id", None, || {
            black_box(get::<Handle>(&black_box("handle42").to_owned()));
        }),
        Case::new("build/get_by_composite_id", None, || {
            black_box(get::<Seat>(black_box(&(2, "handle42"))));
        }),
        Case::new("build/email_and_nick", Some(9), move || {
            black_box(email_and_nick(black_box(&email), black_box(&nick)));
        }),
        Case::new("render/uncached/get_by_id", Some(8), move || {
            black_box(rupa::sql::render_query(&get_query, &Sqlite).expect("renders"));
        }),
        Case::new("render/uncached/email_and_nick", None, move || {
            black_box(rupa::sql::render_query(&filter_query, &Sqlite).expect("renders"));
        }),
        Case::new("render/cached/get_by_id", None, move || {
            black_box(
                cache
                    .render(cached_get.statement(), &Sqlite)
                    .expect("renders"),
            );
        }),
        Case::new("render/cached/email_and_nick", None, move || {
            black_box(
                filter_cache
                    .render(cached_filter.statement(), &Sqlite)
                    .expect("renders"),
            );
        }),
        Case::new("decode/member", Some(2), move || {
            black_box(Member::from_row(black_box(&row)).expect("decodes"));
        }),
    ]
}

/// SQLite, in memory: the pool, the executor (sync, and async through
/// `Blocking`) and each repository layer.
pub fn sqlite() -> Vec<Case> {
    let pool = seeded_pool();
    let database = Database::new(Blocking(seeded_pool()));
    let pool_database = Database::new(Blocking(seeded_pool()));
    let exec = seeded_executor();
    let repo = MembersRepo::new(seeded_pool());
    let filter_repo = MembersRepo::new(seeded_pool());
    let shared: Arc<dyn AsyncMembers> = Arc::new(AsyncMembersRepo::new(seeded_pool()));
    let erased: Arc<dyn AsyncMembers> = Arc::new(AsyncMembersRepo::new(Database::new(Blocking(
        seeded_pool(),
    ))));
    let erased_filter = Arc::clone(&erased);
    let (mut exec_id, mut repo_id, mut shared_id, mut erased_id) = (ids(), ids(), ids(), ids());
    let (mut repo_lookup, mut erased_lookup) = (Lookups::new(), Lookups::new());
    let handle_repo = HandlesRepo::new(seeded_pool());
    let handle_names: Vec<String> = (1..=MEMBERS).map(handle_name).collect();
    let mut next_handle = 0;
    let seat_exec = seeded_executor();
    let seat_keys: Vec<(i64, String)> = seats().into_iter().map(|s| (s.team, s.handle)).collect();
    let mut next_seat = 0;
    let blocking = Blocking(seeded_executor());
    let mut blocking_id = ids();
    let writes = {
        let pool = seeded_pool();

        pool.get()
            .expect("connection checked out")
            .connection()
            .execute_batch(NOTES_SQLITE_DDL)
            .expect("notes table created");

        WritesRepo::new(pool)
    };
    let (saves, patches) = (
        WritesRepo::new(seeded_pool()),
        WritesRepo::new(seeded_pool()),
    );
    let note = Note {
        id: 0,
        member: 42,
        body: "a note of some length".to_owned(),
    };
    let (email, nick) = member_fields(42);
    let member = Member {
        id: 42,
        email,
        nick,
    };
    let patch = NickPatch {
        id: 42,
        nick: Some("nick42".to_owned()),
    };

    vec![
        Case::new("pool/checkout_return", Some(0), move || {
            drop(black_box(pool.get().expect("checked out")));
        }),
        Case::new("pool/database_checkout_return", None, move || {
            drop(black_box(ready(pool_database.get()).expect("checked out")));
        }),
        Case::new("pool/database_begin_rollback", None, move || {
            let tx = ready(database.begin()).expect("begins");

            ready(tx.rollback()).expect("rolls back");
        }),
        Case::new("sqlite/executor_by_id", None, move || {
            let id = exec_id();

            black_box(get::<Member>(&id).execute(&exec).expect("runs"));
        }),
        Case::new("sqlite/executor_by_composite_id", None, move || {
            let (team, handle) = &seat_keys[next_seat];

            next_seat = (next_seat + 1) % seat_keys.len();
            black_box(
                get::<Seat>(&(*team, handle.as_str()))
                    .execute(&seat_exec)
                    .expect("runs"),
            );
        }),
        Case::new("sqlite/blocking_executor_by_id", None, move || {
            let id = blocking_id();

            black_box(ready(get::<Member>(&id).execute(&blocking)).expect("runs"));
        }),
        Case::new("sqlite/repo_by_id", Some(12), move || {
            black_box(repo.by_id(repo_id()).expect("runs"));
        }),
        Case::new("sqlite/repo_by_str_id", None, move || {
            let name = &handle_names[next_handle];

            next_handle = (next_handle + 1) % handle_names.len();
            black_box(handle_repo.by_name(name).expect("runs"));
        }),
        Case::new("sqlite/repo_email_and_nick", Some(20), move || {
            let (email, nick) = repo_lookup.next_pair();

            black_box(filter_repo.by_email_nick(email, nick).expect("runs"));
        }),
        Case::new("sqlite/repo_insert", None, move || {
            black_box(writes.add_note(&note).expect("runs"));
        }),
        Case::new("sqlite/repo_update", None, move || {
            black_box(saves.save(&member).expect("runs"));
        }),
        Case::new("sqlite/repo_patch", None, move || {
            black_box(patches.patch(&patch).expect("runs"));
        }),
        Case::new("sqlite/dyn_repo_by_id", None, move || {
            black_box(ready(shared.by_id(shared_id())).expect("runs"));
        }),
        Case::new("sqlite/dyn_repo_database_by_id", None, move || {
            black_box(ready(erased.by_id(erased_id())).expect("runs"));
        }),
        Case::new("sqlite/dyn_repo_database_email_and_nick", None, move || {
            let (email, nick) = erased_lookup.next_pair();

            black_box(ready(erased_filter.by_email_nick(email, nick)).expect("runs"));
        }),
    ]
}

/// A memory database holding the first `rows` seeded members.
fn memory_db(rows: usize) -> MemoryDb {
    let mut db = MemoryDb::new();
    let mut seeded = members();

    seeded.truncate(rows);
    db.register::<Member>();
    insert::<Member>()
        .values(&seeded)
        .affected()
        .execute(&db)
        .expect("members seeded");

    db
}

/// The memory backend through an async executor (`query.execute`) and an
/// async repository: the concrete repository's inherent, unboxed futures
/// against an `Arc<dyn Trait>`'s `RepoFuture`. The backend scans the table, so it
/// runs on one row, plus once on every seeded row to show what a scan costs.
pub fn memory() -> Vec<Case> {
    let static_repo = StaticMembersRepo::new(memory_db(1).into_async());
    let dyn_repo: Arc<dyn AsyncMembers> =
        Arc::new(AsyncMembersRepo::new(memory_db(1).into_async()));
    let scanned: Arc<dyn AsyncMembers> = Arc::new(AsyncMembersRepo::new(
        memory_db(MEMBERS as usize).into_async(),
    ));
    let mut scanned_id = ids();
    let async_db = memory_db(1).into_async();

    vec![
        Case::new("memory/async_executor_by_id", None, move || {
            black_box(ready(get::<Member>(&1).execute(&async_db)).expect("runs"));
        }),
        Case::new("memory/static_repo_by_id", Some(12), move || {
            black_box(ready(static_repo.by_id(1)).expect("runs"));
        }),
        Case::new("memory/dyn_repo_by_id", Some(13), move || {
            black_box(ready(dyn_repo.by_id(1)).expect("runs"));
        }),
        Case::new("memory/dyn_repo_by_id/100_rows", None, move || {
            black_box(ready(scanned.by_id(scanned_id())).expect("runs"));
        }),
    ]
}

/// Every case that needs no server, in table order.
pub fn local() -> Vec<Case> {
    let mut cases = sans_io();

    cases.extend(sqlite());
    cases.extend(memory());

    cases
}
