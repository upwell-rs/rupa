# Enforce foreign keys on plain rusqlite connections

**Branch:** fix/driver-rusqlite/264-foreign-keys
**Issue:** #264

## Goal

Every `SqliteExecutor` enforces references, whichever SQLite it links and however the
connection was made, with a way to turn that off.

The issue holds only for part of the builds. With the default `bundled` feature,
`libsqlite3-sys` compiles SQLite with `SQLITE_DEFAULT_FOREIGN_KEYS=1`, so a plain executor
already enforces references. Built against a system SQLite (`sqlite-unbundled`), it doesn't.
A caller's connection that has the pragma off is not corrected on either build. Measured in a
scratch copy: `PRAGMA foreign_keys` on `open_in_memory()` reads 1 bundled and 0 with the
system's SQLite 3.55.0.

## Acceptance criteria

- `SqliteExecutor::new`, `open` and `open_in_memory` turn `PRAGMA foreign_keys` on, on bundled
  and system SQLite.
- `SqliteExecutor::set_foreign_keys(bool)` turns it off and on again.
- Inserting a row with a missing reference on a plain in-memory executor fails with
  `ErrorKind::Constraint(ConstraintKind::ForeignKey)`.
- The pool behaves as before: `SqliteManager::foreign_keys(false)` still turns enforcement off,
  and an `on_connect` hook still has the last word.

## Approach

- `new` becomes a private `wrap` (today's body) plus `set_foreign_keys(true)`. `open` and
  `open_in_memory` already go through `new`.
- The pool's `connect` calls `wrap` instead of `new`. Otherwise `new` would override
  `foreign_keys(false)` and whatever `on_connect` set.
- The option is a setter, like `set_statement_cache_size`, so `new` keeps its signature. A
  caller who wants enforcement off calls it after `new`.
- SQLite silently ignores this pragma inside a transaction. rupa's own transactions borrow the
  executor, so `&mut self` rules them out; only a hand-written `BEGIN` can hit this. It is
  documented, not checked.
- Two tests that turned the pragma on by hand stop doing so and rely on the default.
- No change for sqlx: it turns foreign keys on for single connections itself.

**Effect on users.** Only builds with a system SQLite, or callers passing a connection with the
pragma off, see a difference: orphan writes now fail, and a migration that rebuilds a referenced
table on a single connection now runs with enforcement on. `DROP TABLE` then deletes the rows
first, which can cascade into child tables. Bundled builds, pools and sqlx already work like
this. A script cannot turn the pragma off (the migration authorizer denies it), so
`docs/migrations.md` says to do it on the connection before `apply`.

The prototype of this change passed on both builds: the driver's tests, plus the migration
examples bundled and sqlx's SQLite migration tests on system SQLite. Clippy was clean for the
two crates it touched. Removing the pragma from `new`, or letting the pool call `new`, each
failed the test meant to catch it.

## Rules check

- GENERAL-2: the one silent case, the pragma inside a transaction, is documented on the method.
- GENERAL-17: one method sets the pragma for an executor; the pool keeps its own setting.
- GENERAL-18: a test starts from a connection with the pragma off, so it fails without the fix
  on bundled SQLite too.
- GENERAL-21: pre-release (`0.1.0-pre.4`), and the issue asks for the new default. The commit body
  states the effect on system-SQLite builds.
- RUST-7: the `bool` follows `SqliteManager::foreign_keys(bool)`, as the issue asks.
- Project: `CHANGELOG.md` is not edited by hand.

## Stacks

- **Stack 1**: base `release/stable-api`
  1. `fix/driver-rusqlite/264-foreign-keys`: T1
- **No branch**: T2

## Files to touch

- `crates/rupa-driver-rusqlite/src/lib.rs`
- `crates/rupa-driver-rusqlite/src/pool.rs`
- `crates/rupa-driver-rusqlite/tests/foreign_keys.rs` (new)
- `crates/rupa-driver-rusqlite/tests/migrations/failures.rs`
- `crates/rupa-conformance/src/migrations/cases/keys.rs`
- `docs/migrations.md`
- `../rupa.wiki/Driver-rusqlite.md`, `../rupa.wiki/Guide-Testing.md` (separate repository)

## Open questions

None

## Tasks

- [x] **T1 — Enforce foreign keys on every executor** (GENERAL-2, GENERAL-18) — tier: junior;
  files: the first six above; changes: "T1 in detail" below; done when:
  `cargo test -p rupa-driver-rusqlite` passes as is and with `LIBSQLITE3_SYS_USE_PKG_CONFIG=1`
  (its own `CARGO_TARGET_DIR`), `cargo test -p rupa-driver-sqlx --test migrations sqlite` passes,
  and `cargo fmt --all --check` and
  `cargo clippy --workspace --all-targets --all-features -- -D warnings` are clean
- [ ] **T2 — Drop the manual pragma from the wiki** — tier: junior; depends on: T1;
  files: `../rupa.wiki/Driver-rusqlite.md`, `../rupa.wiki/Guide-Testing.md`; changes: "T2 in
  detail" below, left uncommitted until T1 has merged and the owner approves the push; done when:
  `grep -n 'pragma_update(None, "foreign_keys", true)' ../rupa.wiki/*.md` finds nothing
- [x] **Review** — `workflow:review` passes on the whole change

## T1 in detail

`crates/rupa-driver-rusqlite/src/lib.rs`, under `# Semantics` in the crate docs, replace the
paragraph with:

```text
//! [`SqliteExecutor::new`] enables `PRAGMA case_sensitive_like`, so `LIKE`
//! is case-sensitive as in Postgres, and `PRAGMA foreign_keys`, so
//! references are enforced (see [`SqliteExecutor::set_foreign_keys`]).
```

Same file, in `impl SqliteExecutor`: rename today's `new` to a private `wrap`, keep its body, give
it the doc below, and add the other two methods (`set_foreign_keys` after
`set_statement_cache_size`):

```rust
/// Wraps a connection, enabling foreign keys and Postgres-compatible
/// `LIKE` semantics.
pub fn new(conn: rusqlite::Connection) -> Result<Self, SqliteError> {
    let mut exec = Self::wrap(conn)?;
    exec.set_foreign_keys(true)?;

    Ok(exec)
}

/// Wraps a connection, leaving its `foreign_keys` setting as it is.
fn wrap(conn: rusqlite::Connection) -> Result<Self, SqliteError>

/// Sets `PRAGMA foreign_keys`, so references are enforced as in Postgres
/// (on by default).
///
/// SQLite ignores the change while a transaction is open on the
/// connection.
pub fn set_foreign_keys(&mut self, on: bool) -> Result<(), SqliteError> {
    Ok(self.connection().pragma_update(None, "foreign_keys", on)?)
}
```

`crates/rupa-driver-rusqlite/src/pool.rs`, `ManageConnection::connect`:
`SqliteExecutor::new(self.open()?)?` becomes `SqliteExecutor::wrap(self.open()?)?`.

`crates/rupa-driver-rusqlite/tests/migrations/failures.rs`,
`failed_commit_releases_sqlite_writer_lock_before_returning`: remove the statement that runs
`PRAGMA foreign_keys = ON`.

`crates/rupa-conformance/src/migrations/cases/keys.rs`,
`case_composite_keys_apply_and_enforce_on_every_dialect`: remove the
`if dialect(h) == DialectId::Sqlite { … }` block and the imports it leaves unused (`DialectId`,
`raw`, `dialect`).

`docs/migrations.md`, after "Changes SQLite can only make by rebuilding a table are not offered;
write them as SQL.", add to the same paragraph:

```text
Foreign keys are enforced while they run, so dropping a table that others
reference deletes its rows first, which fails or cascades into them. A script
cannot turn that off; with rusqlite, call
`SqliteExecutor::set_foreign_keys(false)` on the connection before `apply`.
```

New `crates/rupa-driver-rusqlite/tests/foreign_keys.rs`:

```rust
//! `PRAGMA foreign_keys`: references are enforced on every connection,
//! unless turned off.

use rupa::core::exec::ExecError as _;
use rupa::prelude::*;
use rupa::sync::Pool;
use rupa::{ConstraintKind, ErrorKind, PoolConfig};
use rupa_driver_rusqlite::{SqliteError, SqliteExecutor, SqliteManager, SqlitePool, SqliteTarget};
use rusqlite::Connection;

const SCHEMA: &str = "CREATE TABLE authors (id INTEGER PRIMARY KEY); \
     CREATE TABLE books (author_id INTEGER NOT NULL REFERENCES authors (id));";

/// A connection that doesn't enforce references, whatever default SQLite was
/// compiled with.
fn unenforced() -> Connection {
    let conn = Connection::open_in_memory().expect("open");
    conn.pragma_update(None, "foreign_keys", false)
        .expect("turn foreign keys off");

    conn
}

/// Creates the tables and inserts a book whose author doesn't exist.
fn insert_orphan(exec: &mut SqliteExecutor) -> Result<u64, SqliteError> {
    exec.connection()
        .execute_batch(SCHEMA)
        .expect("create tables");

    raw()
        .sql("INSERT INTO books (author_id) VALUES (1)")
        .affected()
        .execute(&*exec)
}

fn assert_refused(result: Result<u64, SqliteError>) {
    let error = result.expect_err("the author doesn't exist");

    assert_eq!(
        error.kind(),
        ErrorKind::Constraint(ConstraintKind::ForeignKey)
    );
}

#[test]
fn an_in_memory_executor_enforces_references() {
    let mut exec = SqliteExecutor::open_in_memory().expect("open");

    assert_refused(insert_orphan(&mut exec));
}

#[test]
fn wrapping_a_connection_turns_enforcement_on() {
    let mut exec = SqliteExecutor::new(unenforced()).expect("wrap");

    assert_refused(insert_orphan(&mut exec));
}

#[test]
fn enforcement_can_be_turned_off_and_on() {
    let mut off = SqliteExecutor::open_in_memory().expect("open");
    off.set_foreign_keys(false).expect("turn off");
    let mut on = SqliteExecutor::new(unenforced()).expect("wrap");
    on.set_foreign_keys(false).expect("turn off");
    on.set_foreign_keys(true).expect("turn on again");

    assert_eq!(insert_orphan(&mut off).expect("not enforced"), 1);
    assert_refused(insert_orphan(&mut on));
}

#[test]
fn a_pool_keeps_its_own_setting() {
    let manager = || SqliteManager::new(SqliteTarget::Memory);
    let orphan = |manager| {
        let pool = SqlitePool::new(manager, &PoolConfig::default()).expect("pool");
        let mut conn = pool.get().expect("connection");

        insert_orphan(&mut conn)
    };

    assert_refused(orphan(manager()));
    assert_eq!(
        orphan(manager().foreign_keys(false)).expect("not enforced"),
        1
    );
    assert_eq!(
        orphan(manager().on_connect(|conn| conn.pragma_update(None, "foreign_keys", false)))
            .expect("the hook has the last word"),
        1
    );
}
```

## T2 in detail

`Driver-rusqlite.md`, "Connecting": replace the paragraph that starts "A single executor turns on
`case_sensitive_like` but" with:

```text
A single executor turns on `case_sensitive_like` and `foreign_keys`, as the pool does.
`db.set_foreign_keys(false)?` turns enforcement off.
```

`Guide-Testing.md`, `migrated()`: remove the comment "A pool turns this on; a bare connection
doesn't." and the `pragma_update` line under it.

## Deviations

The first review found that the planned setter could do harm, so the option changed. The owner
chose the new shape.

- `set_foreign_keys(&mut self, bool)` is replaced by `SqliteExecutor::foreign_keys(self, bool)
  -> Result<Self, SqliteError>`, also where the acceptance criteria name the setter. It takes the
  executor by value, so it cannot be called on a pooled connection, which would have gone back
  to the pool with enforcement off.
- It sends an owed rollback first, then reads the pragma back. When a transaction is still open,
  SQLite ignores the pragma and the call fails with `SqliteError::ForeignKeys` instead of
  reporting success. This covers `new` too. The approach above said only a hand-written `BEGIN`
  could leave a transaction open; a rollback deferred by an open stream does as well.
- `docs/migrations.md` and the wiki text name `foreign_keys(false)` instead of the setter.
- The commit is marked as breaking, so the changelog states the effect.
- Splitting `lib.rs`, now just over 400 lines, is left to a follow-up.
