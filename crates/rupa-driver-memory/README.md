# rupa-driver-memory

> [!WARNING]
> **A test double, not a database.** This backend is for small, quick tests only. It imitates
> PostgreSQL partly and is not meant for real use, not even for prototypes. For anything beyond a
> quick test, use SQLite's in-memory mode (`rupa-driver-rusqlite`, or `rupa-driver-sqlx` with
> SQLite, on a `:memory:` database).

## Role

In-memory backend: evaluates the IR directly, never renders SQL. A test double for rupa's own tests
and the conformance suite, and for quick tests of code built on rupa.

## Usage

`MemoryDb` (a sync executor, feature `sync`) or `db.into_async()` (`AsyncMemoryDb`, feature `async`); register tables with `db.register::<User>()`. Both stream (`query.execute(&db)` on a streamed query), from a snapshot of the whole result: streaming here does not bound memory use. `MemoryDb::table_rows` (formerly `rows`) dumps a table. Usually enabled through a feature of the `rupa` facade.

## Internal role

`eval` evaluates expressions with Postgres semantics; `group` groups rows and computes aggregates with PostgreSQL's `NULL` semantics; `table` holds rows and row scopes; transactions snapshot the tables.

## Feature flags

| feature | adds |
|---|---|
| `chrono`, `uuid` (default) | date/time and UUID values |
| `decimal` | `Decimal<P, S>` values |
| `sync` | `MemoryDb` as a `rupa_core::sync` executor (not default; the facade's `sync` sets it) |
| `async` | `AsyncMemoryDb`, a `rupa_core::asynchronous` executor (not default; the facade's `async` sets it) |
| `dynamic` | `MemoryDriver`, the registry entry (implies `async`) |
