# Caching rendered SQL and prepared statements

Status: **implemented** (2026-10-17). Closes the statement-caching item
agreed in milestone 2.

A repeated query now skips both of its fixed costs:

| layer | cache | key | scope | bound |
|---|---|---|---|---|
| rendering (`rupa-sql`) | `RenderCache` | statement **shape** + dialect | process-wide | LRU, 1024 shapes, sharded |
| parsing/planning (the database) | native prepared statements | SQL text | per connection | LRU, per driver (below) |

## Rendered SQL, by shape

### The rule: values never enter the cache

The key is the statement's *shape*. One pass over the IR emits a token
stream:

- the dialect id and its capability set;
- every node kind and operator;
- identifiers, by the address and length of their `&'static str`;
- JSON path steps, cast types, and list lengths (an `IN` list of 3 items is a
  different shape from one of 4);
- a bare "parameter here" token per bound value.

The stream is both the key and the equality check. Its hash only picks a
shard and a bucket, and a hit requires the stored stream to be *identical*.
So two statements share SQL only if the renderer would produce the same text
for both.

An entry holds the SQL text (`Arc<str>`, shared with callers) and a
**binding plan**: for each placeholder, which of the shape's parameters fills
it. A hit clones the *caller's* values through the plan. No value, not even a
redacted one, is stored, logged, or compared. This is what "don't cache with
actual params" means here: two calls with different values share SQL text,
and nothing else.

### Why a plan, and how it's recorded

Usually placeholder *n* is the *n*th parameter of the IR, and the plan is
stored as "identity" (`None`). But not always: MySQL emulates `NULLS LAST` by
rendering a sort key twice, so a parameter inside it fills two placeholders.
Rather than mirror the renderer's emission order in the cache, which would be
two pieces of code that must agree forever, the renderer *reports* it. On a
miss, the writer records the address of the IR value behind each placeholder,
and the cache maps those addresses back to the shape's parameter positions.
Any placeholder whose value isn't an IR parameter makes the statement
uncacheable.

### DSL functions

DSL calls are lowered at render time by user code. A lowering sees the
statement's structure and its constants, never a bound value:
`DslCall::lower` hands it each `ExprNode::Value` as an `ExprNode::Param`
slot and puts the values back into what it returns. So a statement lowers
the same way for every value it is run with, which is what lets a
repository statement be rendered once per dialect (#36). Constants
(`ExprNode::Const`: a `#[dsl::function]` parameter that isn't an `Expr<T>`,
or `Expr::constant` inside a lowering) are part of the statement and may
choose its SQL.

The shape pass still lowers first and shapes the *lowered* statement, so a
lowering that picks its SQL by a constant yields one shape per constant
(tested). The cost is one clone of statements that use DSL functions.

#### Migrating a lowering that matched on a value

Before 0.1 a lowering could match on `ExprNode::Param(Value)`. Now the value
reaches it as a slot, so that match never fires. Such a lowering takes a
constant argument instead (`fn f(s: Expr<String>, mode: &str)`), or the
choice moves into Rust before the query is built (call one of two
functions). `ExprNode::Param` holds a `Slot`; builder values are
`ExprNode::Value`; a `DslFnDef` is built with `DslFnDef::new(name, lower)`
and `.with_eval(eval)`.

Migration checksums don't change: the encoder writes `Value` and `Const`
nodes as the `param` record it wrote for the old `Param(Value)`, and
`json_has_key` lowers to the same nodes as before, so plans that use DSL
calls keep their checksums.

### What bypasses the cache

| case | why |
|---|---|
| `ApplySecurity` (RLS context) | its parameters are created during rendering; it runs once per transaction anyway |
| SQL longer than 16 KiB | huge multi-row inserts and long `IN` lists would crowd out the common shapes |
| render errors | returned, never cached |
| capacity `0` | `rupa_sql::render_cache().set_capacity(0)` turns caching off |
| raw SQL with `ident` or `sql_unchecked`, in a subquery too | its text is made at run time, so every text would take an entry |

For the last kind of statement `CachedSql::keep` is `Keep::Once`, also with
the cache turned off. It tells a driver to prepare the statement without
keeping it, so run-time text doesn't fill the connection's statement cache
either. Static raw SQL (`raw().sql(..)`, with any bound values) is cached like
every other statement.

`rupa-driver-mysql` keeps that promise only in part: the `mysql` crate has no
prepare that bypasses its statement cache. A `Keep::Once` statement takes a
slot there while it runs and is removed after it, so with a full cache it
pushes one entry out, which is prepared again when it is next needed.

A statement built once (below) is the exception: its text is made once, when
it is first used, so it is rendered and prepared like static SQL whatever it
was made from.

### Bounds and concurrency

`RenderCache` is 16 shards, each a `Mutex` around an O(1) LRU
(`hashlink::LruCache`, a linked hash map in recency order, with a pass-through
hasher, since the keys are already hashes). The lock is held for the lookup
and an `Arc` clone only. Rendering and binding happen outside it, so
connections on different threads rarely contend. The capacity is split evenly
across shards, so one shard can evict while others have room. That is the
usual trade-off for a sharded cache.

`rupa_sql::render_cached` uses the process-wide instance, and every driver
calls it. `RenderCache::stats()` reports hits, misses, bypasses and entries.

## Prepared statements, per connection

Each driver keeps the database's own prepared statements, keyed by the SQL
text above, so the database parses and plans a query once per connection.
Postgres may then switch to a generic plan after a few executions; see
`plan_cache_mode`.

| driver | cache | default | option |
|---|---|---|---|
| tokio-postgres, postgres | `StatementCache`: core LRU of `Statement`s; evicting one closes it on the server; a statement whose execution failed is evicted (it may be stale) | 256 | `PostgresOptions::statement_cache_size` |
| rusqlite | rusqlite's `prepare_cached` LRU | 128 | `SqliteOptions::statement_cache_size` |
| mysql | the `mysql` crate's LRU of server-side statements | 32 | `MySqlOptions::statement_cache_size` |

`0` turns the cache off for that driver. The key is the render cache's
`Arc<str>`, so the Postgres caches store it without copying the text.

## Statements built once

The render cache still builds the statement, walks it for its shape and
copies every value into the IR and the parameter list. A statement whose
structure doesn't depend on its values needs none of that after its first
call. `rupa_core::prepared` holds it once (#36):

- **`StaticQuery<R>`** builds its `Query<R>` on first use, from a `fn`,
  with an `ExprNode::Param(slot)` wherever a call's value goes
  (`Placeholder<A>` stands where an argument of type `A` would, so the
  statement type-checks as if built with the argument). It keeps one
  `Prepared` rendering per dialect, in a `OnceLock`.
- **`Prepared`** is the SQL and what each placeholder binds, in order: a
  slot (the call's value) or a value of the statement (a constant, or a
  value written in it, such as `active = true`). `rupa_sql::prepare`
  renders it. The SQL is exactly what `render` writes for the statement
  with the call's values in place, and the values bind in the same order
  (`rupa-sql/tests/prepare.rs`).
- **`Bound<'a>`** is one call: the statement, the call's values as
  `ValueRef`s (text, bytes and JSON borrowed from the caller), and the
  statement's identity, `StatementId`.

`Executor::execute_bound` runs one. Its default binds the values into a
copy of the statement (`Bound::to_statement`) and calls `execute`, so every
executor runs statements built once unchanged. Wrappers, pools,
transactions and erased handles (`Database`, `BoxExecutor`, `BoxTx`)
forward it. A call with fewer
values than the statement has slots fails with `ResultError::Unbound`
before anything is sent.

The prepared-statement caches above stay keyed by SQL text: a statement
built once renders its SQL once, as an `Arc<str>`, so the lookup costs a
hash of the text and no rendering or copy.

### Repositories

`#[repository]` gives each method whose statement doesn't depend on its
values a `static __rupa_{Trait}_{method}: StaticQuery<R>` beside the trait.
The concrete repository, its inherent async methods and the borrowed
`RepoOn` view (`repo.tx(&tx)`) share it. A call collects its arguments as
`ValueRef`s on the stack (`Bind::bind`; a lookup's key through `KeyRefs`,
which holds up to four parts inline) and runs `execute_bound`. A key its id
can't hold still fails with `ResultError::Key`, before anything is sent.

A method is built per call, as before, when a `$param` shapes the statement
or the statement can't live in a `static`:

- a `$param` that is a whole condition (`filter = $f`), an `in $list`, or a
  direct argument of a DSL function (which may be a constant its lowering
  reads);
- `limit = $n` or `offset = $n`, `page`, `after` and `batches`;
- streams, writes (every CRUD method but `get`), and `Paged` or
  `CursorPage` results, which run more than one statement;
- type or const generics, a parameter type that names `impl`, `Self` or
  `_`, or a result type with a lifetime other than `'static`.

Free `#[query]` functions still return a `Query<R>` built per call: the
caller owns it and may change it before running it.

### Checking them in CI

A statement built once renders on its first call, so a lowering that fails
for one dialect would otherwise fail in production. `rupa::verify!` builds
every statement built once of the repositories it names and renders each
for every SQL dialect, or for the dialects given:

```rust,ignore
#[test]
fn statements_render() {
    rupa::verify!(Users, Orders);
    rupa::verify!(Search; dialects = [rupa::Postgres]);
}
```

It panics listing each method and dialect that can't render, with the
error its first call would return. The list comes from
`<dyn Trait>::__rupa_statics()`, which `#[repository]` emits (hidden).

## Numbers

`--quick`, same machine and run (Windows 11, Rust 1.99):

| benchmark | uncached | cached |
|---|---|---|
| render `get_by_id`, Postgres / MySQL / SQLite | 387 / 452 / 417 ns | 190 / 164 / 163 ns |
| render `select_filtered_page`, Postgres / MySQL / SQLite | 1.09 / 1.80 / 1.49 µs | 342 / 340 / 348 ns |
| render `insert_100` (700 values) | 36–50 µs | 33–35 µs |
| SQLite `get_by_id` end to end (in memory) | 2.33 µs | 2.18 µs |

- **Rendering:** 2.4–5× faster for typical queries. Large multi-row inserts
  gain little, because cloning their bound values dominates either way.
- **End to end:** an in-memory SQLite lookup saves ~150 ns. The rest is
  SQLite and row decoding, and rusqlite already cached the prepared
  statement before this change.
- **Networked databases:** the prepared-statement cache is the bigger win
  there. It removes a round trip per query, which outweighs everything above.

## Not done

- **Render plans for the memory backend.** It evaluates the IR directly, and
  nothing is rendered.
- **Pipelining or batching** of prepared statements. That is a separate
  feature.
