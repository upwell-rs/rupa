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

`MemoryDb` (sync executor) or `db.into_async()` (`AsyncMemoryDb`); register tables with `db.register::<User>()`. Usually enabled through a feature of the `rupa` facade.

## Internal role

`eval` evaluates expressions with Postgres semantics; `table` holds rows and row scopes; transactions snapshot the tables.

## Feature flags

| feature | adds |
|---|---|
| `chrono`, `uuid` (default) | date/time and UUID values |
| `decimal` | `Decimal<P, S>` values |
| `async` | `AsyncMemoryDb` |
| `dynamic` | `MemoryDriver`, the registry entry (implies `async`) |
