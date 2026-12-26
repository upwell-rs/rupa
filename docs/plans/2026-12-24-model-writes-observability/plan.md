# Model writes and observability

**Branch:** feat/345-model-flat-writes
**Issue:** #345, #308, #330

## Goal

`#[derive(Model)]` only reads today. This plan makes it write as well: a model can insert and update
its own table, the to-one rows it joins and the to-many rows it loads, in one atomic call. The
`Insertable` and `Updatable` derives stay, for small insert structs and for patches (owner, Q32).

Beside it, in a stack of its own, applications can see what rupa runs: `tracing` spans, `log` records
with a slow-statement threshold, and `metrics`, each behind its own off-by-default feature (#308).

## Acceptance criteria

Model writes (#345):

- `#[model(entity = E, insert, update)]` lets one struct be read, inserted and updated. A model
  without nested writes works everywhere an `Insertable` or `Updatable` shape does today.
- `insert::<E>().model(&m)` and `update::<E>().model(&m)` write the model and every nested field that
  opted in, all or nothing: on a pool, a connection, an open transaction and `Database`.
- A key the database generates reaches the rows that refer to it, on PostgreSQL, SQLite and MySQL.
- Joined rows are written only with `#[inner_join(insert, update)]` / `#[left_join(..)]`, and loaded
  rows only with `#[loaded(insert, update, delete)]`.
- Rows missing from a saved `#[loaded]` list are kept, unless the field says `delete` (owner, Q33:
  one default, and configurable).
- A child or joined row that does not belong to the parent is never changed: the write fails with a
  typed error and rolls back.
- No operation silently leaves out a field that opted in. What cannot be written does not compile,
  and the error names the token.
- Repositories can take such a model: `#[query(insert, model)]` and `#[query(update, model)]`.

Observability (#308, #330):

- With `tracing`, statements and transactions emit spans. With `log`, statements emit records. With
  `metrics`, statements, transactions and pool checkouts emit counters and histograms.
- Statements slower than a configurable threshold are reported at `WARN`.
- Bound values, SQL text made at run time and database error messages are never emitted.
- With the features off, no clock is read and nothing is allocated for them.
- `PoolStatus`, `PoolConfig`, `DbConfig` and the driver option structs are `#[non_exhaustive]` and can
  still be built by callers.
- With the `aquifer` feature, `DbConfig`, `PoolConfig` and the driver option structs are aquifer
  `Config` types with a schema and defaults, so an application can nest or bind them directly.
- `${KEY:default}` placeholders and environment values work in every field, driver options included.

## Approach

### What a written model looks like

```rust
#[derive(Model)]
#[model(entity = Order, insert, update)]
struct OrderEdit {
    #[id] id: Option<i64>,
    note: Option<String>,
    #[inner_join(update)] customer: CustomerEdit,
    #[loaded(insert, update, delete)] lines: Vec<LineEdit>,
}

#[derive(Model)]
#[model(entity = Line, insert(parent = order_id), update)]
struct LineEdit { #[id] id: Option<i64>, sku: String, quantity: i32 }

insert::<Order>().model(&order).execute(&db)?;              // Order's id
update::<Order>().model(&order).execute(&db)?;              // ()
update::<Order>().model(&order).returning().execute(&db)?;  // OrderEdit, read back
```

### Rules for the model's own table

- `update` needs `#[id]` on the key fields, as `Updatable` does; the same const check
  (`is_id_fields`) applies. `#[id]` is new on `Model` and allowed on read-only models too.
- A key field is the key's type or `Option` of it. `None` means "not stored yet". Updating a model
  whose own key is `None` is `WriteError::NoKey`.
- Every other written field is a column of the base (plain, or `#[from(column)]`) with exactly the
  column's type. An `Option` is a nullable column and `None` writes `NULL`. There is no patch mode in
  a model: a partial update stays the job of `Updatable`.
- Never written: generated columns (`ColumnMeta::generated`), as in an entity's own insert; keys in an
  update; aggregates; columns of another table (`#[from(Table::column)]`).
- `insert` or `update` on a model with `#[group_by]` or an aggregate is a compile error: its rows are
  no rows of the table.
- `insert` checks the required columns at compile time (`missing_insert_field`). A column the parent
  supplies is declared with `insert(parent = column)`. Such a model can only be inserted under a
  parent, so it gets no `Insertable` impl.

### Which impls the derive emits

| Model | `Insertable` / `Updatable` | `.model(&m)` |
|---|---|---|
| no nested write | yes, so `.value`, `.values`, upsert, `.one`, `.apply` and `#[query(insert)]` work | yes |
| nested write | no: `.value(&m)` would drop the nested rows, so it does not compile and the error points to `.model(&m)` | yes |

### Nested fields

| Field | on insert | on update |
|---|---|---|
| `#[inner_join(insert)]`, `#[left_join(insert)]` | the joined row first; its key fills the base's foreign key. `None` writes `NULL` | nothing |
| `#[inner_join(update)]`, `#[left_join(update)]` | nothing | the joined row, by its own key. `None` changes nothing |
| `#[loaded(insert)]` | every child | children with key `None` |
| `#[loaded(update)]` | nothing | children with a key |
| `#[loaded(delete)]` | nothing | deletes the parent's children that are not in the list |

- A write never moves a row. The base's foreign key changes only through a plain field of the model.
  The joined row must be the one the base refers to after its own update, else
  `WriteError::NotLinked`. The base's foreign key comes from the model when it has that field,
  otherwise from one `SELECT` in the same transaction.
- A child's linked columns always take the parent's values. If the child model has such a field, its
  value is ignored, and the docs say so. Child updates and deletes also filter on the parent's
  values, so a child of another parent matches no row: `WriteError::NotFound`.
- A child whose key the application supplies has no `None` to mark it new. With both `insert` and
  `update`, it is updated, and inserted when no row matched. With a generated key, both options need
  an `Option` key, or the derive reports an error at the field.
- `delete` runs before the updates and inserts, so a freed unique value can be used again. It respects
  the field's `filter`. With `limit` it does not compile: rows beyond the limit were never loaded and
  would be deleted. Rows below a deleted child are the foreign key's business (`ON DELETE`).
- `insert` needs the child's `CanInsert`, `delete` its `CanDelete`; updating needs the shape only, as
  today. The bounds carry the span of the option.
- A written joined or loaded field needs a declared relation. `on = <condition>` with a write option
  is a compile error.
- For a joined insert, the base must not also have a plain field for that foreign key: compile error.
- Nesting is recursive: a child model may have written fields of its own.

### Execution

The builders flatten the model into a plain, non-generic `Graph` before anything runs: a list of
operations, each owning its `Statement`. An operation that needs a key from an earlier one refers to
that node's column, filled in when its outcome arrives.

```mermaid
flowchart LR
  A[joined inserts] --> B[base row]
  B --> C[read keys or links]
  C --> D[joined updates]
  D --> E[child deletes]
  E --> F[child updates]
  F --> G[child inserts]
```

- `Write<R>` (graph plus result type) implements `Execute` for every `Transactional` handle, sync and
  async. Pools use one checkout; an open transaction gets a savepoint, so a failed graph leaves it
  usable. #242 is therefore not needed. A graph of one statement runs without a transaction.
- Keys come back with `RETURNING` where the dialect has it. MySQL reads the row back on the same
  connection: `SELECT <columns> .. WHERE <key> = LAST_INSERT_ID()` for an identity key, by the known
  key otherwise. A key generated by a trigger or default (`Generated::Database`) cannot be read back
  on MySQL: `WriteError::KeyNotReturned`, raised before anything is sent.
- New children without written children of their own go into multi-row inserts, split at
  `DialectId::max_params`. Children with children are inserted one by one, because the order of
  `RETURNING` rows is not guaranteed.
- Row counts: every update must match one row, else `WriteError::NotFound`. MySQL already counts
  matched rows (`CLIENT_FOUND_ROWS`); a conformance case saves an unchanged graph on every driver.
- Errors: `WriteError` is a `#[non_exhaustive]` enum whose variants name the table, carried by the new
  `ResultError::Write`.

### Observability

One hidden module, `rupa_core::observe`, is the only place that knows the three crates. Drivers wrap
the call that sends a statement; `Tx` and the pool glue in core are wrapped once for all drivers.

```rust
pub struct StatementInfo<'a> { pub dialect: DialectId, pub operation: Operation, pub sql: SqlText<'a> }
pub enum Operation { Select, Insert, Update, Delete, Raw, Lock }
pub enum SqlText<'a> { Fixed(&'a str), Runtime }
pub fn now<T, E: ExecError>(info: StatementInfo<'_>, slow: Slow, run: impl FnOnce() -> Result<T, E>) -> Result<T, E>;
pub async fn awaited<T, E: ExecError>(info: StatementInfo<'_>, slow: Slow, run: impl Future<Output = Result<T, E>>) -> Result<T, E>;
```

- `SqlText::Runtime` replaces the text of a statement whose `Keep` says it is not cached: it holds SQL
  or names made at run time, which may contain data. Other SQL contains placeholders only.
- A failure records `ErrorKind`, never the message: PostgreSQL puts values in it
  (`Key (email)=(..) already exists`).
- A dropped async call is recorded as `cancelled`.
- Targets are fixed (RUST-18): `rupa::statement`, `rupa::transaction`, `rupa::pool`. Span fields use
  the OpenTelemetry names `db.system.name`, `db.operation.name`, `db.query.text`.
- `PoolConfig::slow_statement: Option<Duration>` (`slow_statement = "200ms"` in a file), default
  `None`. Executors opened without a pool get `with_slow_statement(..)`. It has effect with `tracing`
  or `log`.
- With both `tracing` and `log` on, both emit; the docs say to pick one.
- Metrics, with the labels `dialect`, `operation` and `outcome` only, so their number stays bounded:
  `rupa_statement_duration_seconds`, `rupa_transactions_total`,
  `rupa_pool_acquire_duration_seconds`, `rupa_pool_timeouts_total`. The application installs the
  recorder.
- The memory backend renders no SQL and emits only transaction signals.

### Configuration through aquifer

Sealing (#330) and [aquifer](https://github.com/upwell-rs/aquifer) go into one pull request. aquifer
does not replace the sealing: `#[non_exhaustive]` keeps later fields from breaking callers, aquifer
describes and loads the types.

- A feature `aquifer`, off by default and outside `full`: aquifer brings `tracing` and `arc-swap`, and
  rupa's types stay plain serde types without it. The dependency is `aquifer = "0.1.0-pre.1"`,
  `default-features = false`, `features = ["derive"]`.
- `PoolConfig`, `PostgresOptions`, `SqliteOptions` and `MySqlOptions` derive it:
  `#[cfg_attr(feature = "aquifer", derive(aquifer::Config))]`, with `#[config(default = "..")]` for
  each default other than `None` or empty.
- `Default` stays, for code that builds a config by hand. A test binds an empty table to each type and
  compares it with `Default`, so the two cannot drift.
- `DbConfig` cannot derive: its `Deserialize` is written by hand, because the driver options sit
  beside the shared fields. Its private `Raw` struct moves to module level and derives; `DbConfig`
  implements `Config` by hand with `Raw`'s `SCHEMA` and `DEFAULTS`, and `Codec` through
  `codec_via_serde!`.
- No `ConfigPath`: where the database section lives is the application's choice.
- Driver options are collected as JSON values before their type is known, so a placeholder arrives
  there as text. Tried on 2026-12-24: `foreign_keys = "${X:false}"` fails with
  `invalid type: string "false", expected a boolean`, while the same works in `[pool]`. Boolean and
  number options therefore also accept their text form, with or without aquifer.
- `Registry` and `connect` keep taking a `DbConfig`. Reloading a live pool is not part of this.

aquifer is a public dependency and still a pre-release, and its unreleased branch already differs. rupa
uses only the derive, `Config` and `Codec`. Before rupa 0.1.0 is released, aquifer 0.1.0 has to be out,
or the feature is left out of that release.

### Not in this plan

Optimistic locking (#343), many-to-many (#344), `RETURNING` on update and delete (#332), pool health
and draining (#309), `Option<Cow<_>>` patches (#282), and one checkout per read query on `Database`
(#242). Until #343, a saved model overwrites newer data in the columns it has, and `delete` removes
children another writer added in between; the docs say both.

### Order and compatibility

The two stacks share no work and can be built at the same time, with at most two cargo builds in
parallel. Model writes are additive. Sealing the config structs breaks struct literals, so that pull request is
marked breaking and has to land before 0.1. Each pull request aims at 500–1000 code lines
(`rustloc diff <base>..HEAD -e "crates/rupa-conformance/**"`). Both stacks are registered with
`gh stack`.

## Rules check

- GENERAL-1, GENERAL-2 — the tables above cover missing, foreign and unsaved rows; nothing opted in is skipped silently.
- GENERAL-3, RUST-9 — `WriteError` is typed and wrapped with its source; no string variants.
- GENERAL-4 — a failed or cancelled graph drops its `Tx`, which already rolls back or poisons.
- GENERAL-6, RUST-7 — `Operation`, `SqlText` and the write options are enums, not strings or booleans.
- GENERAL-7 — graph statements are IR with bound values; no SQL text is concatenated.
- GENERAL-9, RUST-19 — no values, run-time SQL or driver messages are emitted; T9 to T12 test it.
- GENERAL-11 (manual) — new optional dependencies `tracing` 0.1, `log` 0.4 and `metrics` 0.25 (MIT, or MIT/Apache-2.0), without default features where possible. `aquifer` 0.1.0-pre.1 (MIT OR Apache-2.0, the owner's own crate) was asked for by the owner; its `toml` feature is a dev-dependency for tests. Approving this plan approves the four. No other new dev-dependency: tests use a small subscriber, logger and recorder of their own.
- GENERAL-16 — `read_model/expand.rs` (920 lines) and `parse.rs` (523) are split before they grow.
- GENERAL-18 (manual) — every behaviour step ships tests; graphs run in the conformance suite on every driver.
- GENERAL-21 (manual) — only #330 breaks callers; approving this plan approves that break before 0.1.
- RUST-12 — `observe` holds no guard across `.await`; spans are entered per poll.
- RUST-15 — new public enums and structs are `#[non_exhaustive]`; `Write` is `#[must_use]`.
- RUST-16 — no subscriber, logger or recorder is installed; `.model(..)` stays usable without repositories.

## Stacks

- **Stack 1**: base `release/stable-api`
  1. `feat/345-model-flat-writes`: T1, T2
  2. `feat/345-write-graph`: T3
  3. `feat/345-loaded-writes`: T4
  4. `feat/345-joined-writes`: T5
  5. `feat/345-repository-model-writes`: T6, T7
- **Stack 2**: base `release/stable-api`
  1. `feat/330-config`: T8
  2. `feat/308-tracing`: T9, T10
  3. `feat/308-log`: T11
  4. `feat/308-metrics`: T12, T13

## Files to touch

- `crates/rupa-macros/src/read_model/` (`expand.rs` and `parse.rs` split; new `write/`), `crates/rupa-macros/src/capability/write.rs`
- `crates/rupa-macros/src/query/{attr,crud}.rs`, `crates/rupa-macros/src/repository/`
- `crates/rupa-macros/src/doc/derive_model.md`, `crates/rupa-macros/tests/`, `crates/rupa-macros/tests/ui/`
- `crates/rupa-core/src/model/write/` (new), `crates/rupa-core/src/exec/graph/` (new), `crates/rupa-core/src/exec/{sync,asynchronous}.rs`
- `crates/rupa-core/src/builder/{insert,update}.rs`, `crates/rupa-core/src/join/relation.rs`, `crates/rupa-core/src/error.rs`
- `crates/rupa-core/src/connection/borrowed.rs`
- `crates/rupa-core/src/config/`, `crates/rupa-core/src/registry/options.rs`, `crates/rupa-core/src/pool/`
- `crates/rupa-core/src/observe/` (new), `crates/rupa-core/src/tx/{sync,asynchronous}.rs`
- `crates/rupa-driver-*/src/` (executors, statements, portals, pools)
- `crates/rupa-conformance/src/joins/`, `crates/rupa-bench/tests/allocs.rs`, `crates/rupa/examples/`
- `crates/rupa-core/src/config/{text,aquifer}.rs` (new)
- `Cargo.toml`, `crates/*/Cargo.toml`, `.github/workflows/ci.yml`, `README.md`, `docs/`

## Open questions

None. The owner answered Q32 (the old derives stay) and Q33 (keep by default, configurable) on
2026-12-24.

## Tasks

- [x] **T1 — Split the model derive's files** (GENERAL-16, RUST-2) — tier: standard; files: `crates/rupa-macros/src/read_model/{expand,parse}.rs` become `crates/rupa-macros/src/read_model/expand/{mod,fields,loaded,joins,presence,bounds}.rs` and `crates/rupa-macros/src/read_model/parse/{mod,field,loaded,join}.rs`; moves only, no change in output; done when: `cargo nextest run -p rupa-macros` passes with no snapshot or `.stderr` changed, and no file in `read_model/` is over 400 lines
- [x] **T2 — A model writes its own table** (GENERAL-1, GENERAL-18) — depends on: T1; done when: `cargo nextest run -p rupa-macros -p rupa-core` passes
  - [x] **T2.1 — Parse the write options** — tier: standard; files: `crates/rupa-macros/src/read_model/parse/mod.rs`, `crates/rupa-macros/src/read_model/parse/write.rs` (new); adds: `#[id]` on fields, `insert`, `insert(parent = column)` and `update` in `#[model(..)]`, as an enum-based `WriteOptions` holding each option's span; repeated and unknown options are errors at the token; copy: `capability/granted.rs` `EntityCapabilities::parse`; done when: `cargo check -p rupa-macros` passes and unit tests cover each option and each error
  - [x] **T2.2 — Emit the write shapes** — tier: senior (const column filtering, generics); depends on: T2.1; files: `crates/rupa-macros/src/read_model/write/{mod,flat}.rs` (new), `crates/rupa-macros/src/capability/write.rs`, `crates/rupa-core/src/column/__private.rs`; emits `Insertable<Base>` and `Updatable<Base>` through the helpers of `capability/write.rs`; columns generated by the database are filtered through `ColumnMeta::generated` in const code outside the impl; `Option` keys go through a hidden `KeyField` trait for `T` and `Option<T>`; generic models get the same bounds as shapes; done when: a new `crates/rupa-macros/tests/model_writes.rs` covers insert, bulk insert, upsert, `.one`, `.apply`, renamed columns, `NULL`, composite and `Option` keys and a generic model on in-memory SQLite
  - [x] **T2.3 — Compile-fail cases** — tier: junior; depends on: T2.2; files: `crates/rupa-macros/tests/ui/model_write_{no_id,wrong_id,wrong_type,missing_required,aggregate,option_twice,parent_unknown}.rs` with `.stderr`; copy: `crates/rupa-macros/tests/ui/companion_missing_required.rs`; done when: the `ui` test passes and each error points at the option or field named in Approach
  - [x] **T2.4 — Document flat writes** — tier: junior; depends on: T2.2; files: `crates/rupa-macros/src/doc/derive_model.md`; adds: a "Writing" section with the rules for the model's own table and a doctest; also corrects the sentence that models with `#[loaded]` fields "can't be streamed yet"; done when: `cargo test --doc -p rupa-macros` passes
- [x] **T3 — The write graph** (GENERAL-2, GENERAL-3, GENERAL-4) — depends on: T2; done when: `cargo nextest run -p rupa-core` passes, and `cargo check -p rupa-core --no-default-features` alone and with `sync`, `async` and `dynamic`
  - [x] **T3.1 — Graph, traits and errors** — tier: senior (the contract every later step builds on); files: `crates/rupa-core/src/exec/graph/{mod,op,keys}.rs` (new), `crates/rupa-core/src/model/write/mod.rs` (new), `crates/rupa-core/src/error.rs`; adds: `Graph`, `NodeId`, `Graph::next(dialect)` and `Graph::feed(outcome)` as a sans-I/O state machine; `InsertModel` and `UpdateModel` with `#[diagnostic::on_unimplemented]`; `WriteError::{NoKey, NotFound, NotLinked, KeyNotReturned}` and `ResultError::Write`; `RETURNING` and the MySQL read-back; done when: unit tests feed outcomes by hand and check the statements for each dialect and every `WriteError`
  - [x] **T3.2 — Run a graph atomically** — tier: senior (async `Send` futures over `Transactional::Tx`, cancellation); depends on: T3.1; files: `crates/rupa-core/src/exec/graph/{sync,asynchronous}.rs` (new), `crates/rupa-core/src/exec/graph/tests.rs` (new); adds: `Write<R>` and its `Execute` impls; done when: tests with the fake connections prove begin and commit, a savepoint inside a transaction, no transaction for one statement, rollback on error and poisoning on cancellation
  - [x] **T3.3 — `.model(..)` on the builders** — tier: standard; depends on: T3.1; files: `crates/rupa-core/src/builder/{insert,update}.rs`, `crates/rupa-core/src/builder/model_tests.rs` (new); adds: `InsertBuilder::model` giving `Write<E::Id>`, `UpdateBuilder::model` giving `Write<()>`; done when: the new tests pass
  - [x] **T3.4 — Emit the graph traits for flat models** — tier: standard; depends on: T3.1; files: `crates/rupa-macros/src/read_model/write/graph.rs` (new), `crates/rupa-macros/src/read_model/write/mod.rs`; done when: `insert::<E>().model(&m)` returns the generated id in `crates/rupa-macros/tests/model_writes.rs`
- [x] **T4 — Write loaded children** (GENERAL-1, GENERAL-7) — depends on: T3; done when: the new conformance cases pass on memory, SQLite, PostgreSQL and MySQL with every driver
  - [x] **T4.1 — Children in the graph** — tier: senior (ordering, batching, ownership checks); files: `crates/rupa-core/src/model/write/children.rs` (new), `crates/rupa-core/src/exec/graph/op.rs`; adds: child inserts batched by `max_params`, updates and deletes filtered by the parent's link, update-then-insert for keys the application supplies; reuses `LoadField::link` of `model/load/field.rs`; done when: unit tests check the statement list for each row of the Nested fields table, empty lists, `Option` children, two levels of nesting and a batch over the limit
  - [x] **T4.2 — `#[loaded(insert, update, delete)]`** — tier: standard; depends on: T4.1; files: `crates/rupa-macros/src/read_model/parse/loaded.rs`, `crates/rupa-macros/src/read_model/write/children.rs` (new); done when: `crates/rupa-macros/tests/model_writes_loaded.rs` passes, including that `.value(&m)` no longer compiles for such a model
  - [x] **T4.3 — Conformance cases** — tier: standard; depends on: T4.2; files: `crates/rupa-conformance/src/joins/writes.rs` (new), `crates/rupa-conformance/src/joins/mod.rs`; cases: insert with generated keys over two levels, save unchanged, add, change, keep missing, delete missing, delete with a filter, a child of another parent, a failure in the last statement leaving nothing behind, the same inside an open transaction and on `Database`; done when: the cases pass on every driver
  - [x] **T4.4 — Compile-fail cases** — tier: junior; depends on: T4.2; files: `crates/rupa-macros/tests/ui/model_loaded_{delete_with_limit,write_no_capability,write_plain_generated_key,write_child_not_writable,value_with_children}.rs` with `.stderr`; copy: `crates/rupa-macros/tests/ui/model_loaded_twice.rs`; done when: the `ui` test passes
- [x] **T5 — Write joined rows** (GENERAL-1) — depends on: T4; done when: the new conformance cases pass with every driver
  - [x] **T5.1 — Relations name their columns in const code** — tier: standard; files: `crates/rupa-core/src/join/relation.rs`, the relation output in `crates/rupa-macros/src/`; adds: a hidden `JoinTo::LINK: &'static [(&'static str, &'static str)]`, new side first; done when: a test compares `LINK` with `LoadField::link` for a plain, a composite and a `table!` relation
  - [x] **T5.2 — Joined rows in the graph** — tier: senior (link checks, order with foreign keys); depends on: T5.1; files: `crates/rupa-core/src/model/write/joined.rs` (new), `crates/rupa-core/src/exec/graph/op.rs`; done when: unit tests cover insert before the base, `None`, update of the linked row, `NotLinked`, the link read from the model and by `SELECT`, and a table joined to itself
  - [x] **T5.3 — `#[inner_join(..)]` and `#[left_join(..)]` options** — tier: standard; depends on: T5.2; files: `crates/rupa-macros/src/read_model/parse/join.rs`, `crates/rupa-macros/src/read_model/write/joined.rs` (new); the required-column check subtracts `LINK`; done when: `crates/rupa-macros/tests/model_writes_joined.rs` passes
  - [x] **T5.4 — Conformance cases** — tier: standard; depends on: T5.3; files: `crates/rupa-conformance/src/joins/writes_joined.rs` (new), `crates/rupa-conformance/src/joins/mod.rs`; done when: insert, update, `None`, a foreign joined row and a model with joined and loaded writes together pass on every driver
  - [x] **T5.5 — Compile-fail cases** — tier: junior; depends on: T5.3; files: `crates/rupa-macros/tests/ui/model_join_{write_on_condition,insert_fk_twice,write_not_writable}.rs` with `.stderr`; copy: `crates/rupa-macros/tests/ui/model_on_refused.rs`; done when: the `ui` test passes
- [x] **T6 — Repositories and reading back** — depends on: T5; done when: `cargo nextest run -p rupa-macros -p rupa-core` passes
  - [x] **T6.1 — Graphs on borrowed `dyn` connections** — tier: senior (object safety, both modes); files: `crates/rupa-core/src/connection/borrowed.rs`, `crates/rupa-core/src/erased/{sync,asynchronous}.rs`; adds: one hidden `DynConnection` method that runs a `Graph` atomically, which works because `Graph` is not generic; done when: tests run a graph through `&dyn DynConnection` over a pool, a connection and a transaction, in both modes
  - [x] **T6.2 — `#[query(insert, model)]` and `#[query(update, model)]`** — tier: standard; depends on: T6.1, T6.3; files: `crates/rupa-macros/src/query/{attr,crud}.rs`, `crates/rupa-macros/src/repository/mod.rs`, `crates/rupa-macros/tests/repository/model_writes.rs` (new); an insert returns the id or, with `returning`, the model; an update returns `()` or the model; done when: the new tests pass for owned, borrowed and `Arc<dyn Trait>` repositories
  - [x] **T6.3 — `.returning()`** — tier: standard; files: `crates/rupa-core/src/exec/graph/returning.rs` (new), `crates/rupa-core/src/builder/{insert,update}.rs`; reads the model back by key, with its loaded fields, in the same transaction, reusing `Query::finish` and `Pending::resume`; done when: a test inserts a graph and gets every generated key and default back
- [x] **T7 — Example, docs and cost** — depends on: T6; done when: every step is done and `cargo doc --workspace --no-deps --features rupa/full,rupa/tls-rustls` has no warnings
  - [x] **T7.1 — Example** — tier: standard; files: `crates/rupa/examples/sqlite_model_writes.rs` (new), `.github/workflows/ci.yml` (the example list); an order with customer and lines, inserted, edited and saved; done when: `cargo run -p rupa --example sqlite_model_writes --features sqlite` succeeds
  - [x] **T7.2 — Guide** — tier: standard; files: `crates/rupa-macros/src/doc/derive_model.md`, `README.md`, `docs/architecture.md`; covers both tables of Approach, when to use `Insertable` and `Updatable` instead, and the overwrite and `delete` warnings; done when: `cargo test --doc -p rupa -p rupa-macros` passes
  - [x] **T7.3 — Allocation pins** — tier: standard; files: `crates/rupa-bench/src/allocs/model.rs`, `crates/rupa-bench/tests/allocs.rs`; done when: a flat `.value(&model)` allocates no more than the same `Insertable` struct, a graph has its own pin, and no existing pin changed
- [ ] **T8 — Seal the config structs and describe them with aquifer** (GENERAL-11, GENERAL-21, RUST-15) — done when: `cargo nextest run --workspace --features rupa/full -E 'not binary(migrations)'` and `cargo check -p rupa --features aquifer` pass; the pull request is marked breaking
  - [ ] **T8.1 — Seal and add setters** — tier: standard; files: `crates/rupa-core/src/config/{mod,pool,options}.rs`, `crates/rupa-core/src/pool/mod.rs`, `crates/rupa-core/src/registry/options.rs`; adds: `#[non_exhaustive]` on `PoolStatus`, `PoolConfig`, `DbConfig`, `PostgresOptions`, `SqliteOptions`, `MySqlOptions` and `DriverOptions`; a setter for every public field that lacks one, `new()` where `Default` is missing, and `PoolStatus::new(max_size, size, idle)`; done when: `cargo nextest run -p rupa-core` passes
  - [ ] **T8.2 — Move the callers** — tier: junior; depends on: T8.1; files: `crates/rupa-driver-sqlx/src/{mysql,postgres,sqlite}/pool.rs` (add `..` to the destructuring), `crates/rupa-driver-mysql/tests/conformance.rs`, `crates/rupa-driver-rusqlite/tests/pool.rs`, `crates/rupa-driver-sqlx/tests/mysql.rs`, `docs/comparison.md` (setters instead of literals); done when: `cargo check --workspace --all-targets --features rupa/full` passes
  - [ ] **T8.3 — Options accept text** — tier: standard; depends on: T8.1; files: `crates/rupa-core/src/config/text.rs` (new), `crates/rupa-core/src/config/{mod,options}.rs`, `crates/rupa-core/src/config/tests.rs`; adds: serde helpers for `bool` and `Option<usize>` that take the value or its text; tests: `foreign_keys = "false"` → `false`, `statement_cache_size = "16"` → `Some(16)`, `foreign_keys = "maybe"` → an error naming the field, unknown keys still refused; done when: `cargo nextest run -p rupa-core` passes
  - [ ] **T8.4 — The `aquifer` feature** — tier: standard; depends on: T8.3; files: `Cargo.toml`, `crates/rupa-core/Cargo.toml`, `crates/rupa/Cargo.toml`, `.github/workflows/ci.yml` (feature list), `crates/rupa-core/src/config/{mod,pool,options}.rs`, `crates/rupa-core/src/config/aquifer.rs` (new, the hand-written impls), `crates/rupa-core/src/config/aquifer/tests.rs` (new); done when: tests bind each type from an empty table and compare it with `Default`, read placeholders in `url`, `[pool]` and the driver options, check the schema's defaults, bind a `DbConfig` nested in an application's config, and show that an error never contains the URL's password
  - [ ] **T8.5 — Document it** — tier: junior; depends on: T8.4; files: `README.md` (the configuration section and the feature table), `crates/rupa-core/src/config/mod.rs` (module docs); adds: an application struct with `#[config(nested)] database: DbConfig` loaded with `ConfigManager`; done when: `cargo test --doc -p rupa -p rupa-core` passes
- [ ] **T9 — The observation layer, with `tracing`** (GENERAL-9, GENERAL-11, RUST-18) — depends on: T8; done when: `cargo nextest run -p rupa-core --all-features` passes and `cargo tree -p rupa --features full` lists no direct rupa dependency on `tracing`
  - [ ] **T9.1 — The `observe` contract** — tier: senior (the seam of all drivers and all three features; cancellation); files: `crates/rupa-core/src/observe/{mod,statement,transaction}.rs` (new), `crates/rupa-core/src/config/pool.rs`; adds: the signatures in Approach, `Slow`, a transaction guard, `PoolConfig::slow_statement` with its setter; every function passes straight through without features; done when: it compiles with each mode, and a test shows that no clock is read without a feature
  - [ ] **T9.2 — Feature wiring** — tier: junior; depends on: T9.1; files: `Cargo.toml`, `crates/rupa-core/Cargo.toml`, `crates/rupa/Cargo.toml`, `.github/workflows/ci.yml`; adds: `tracing = { version = "0.1", default-features = false, features = ["std"] }` as a workspace dependency, optional in `rupa-core` as `dep:tracing`; `tracing = ["rupa-core/tracing"]` in the facade, outside `full`; `tracing` in the CI feature list; done when: `cargo check -p rupa --features tracing` passes
  - [ ] **T9.3 — Spans** — tier: standard; depends on: T9.2; files: `crates/rupa-core/src/observe/spans.rs` (new), `crates/rupa-core/src/observe/spans/tests.rs` (new); statement spans, the `WARN` event of a slow statement, and transaction spans ending as `committed`, `rolled_back` or `dropped`; done when: tests with a small subscriber check fields, parent spans, errors as `ErrorKind`, cancellation, and that a bound value, run-time SQL and an error message never appear
  - [ ] **T9.4 — Transactions in core** — tier: standard; depends on: T9.1; files: `crates/rupa-core/src/tx/{sync,asynchronous}.rs`; `Tx` holds the guard (zero-sized without features), and statements run through it have its span as parent; done when: `cargo nextest run -p rupa-core` passes
- [ ] **T10 — Drivers report their statements** — depends on: T9; done when: a shared conformance check sees one observation per statement, bound statement and stream on every SQL driver
  - [ ] **T10.1 — tokio-postgres** — tier: standard; files: `crates/rupa-driver-tokio-postgres/src/{statement,portal,executor,pool}.rs`; wraps sending in `dispatch`, `dispatch_bound` and the cursors, adds `with_slow_statement`, and passes the pool's threshold on; done when: `cargo nextest run -p rupa-driver-tokio-postgres` passes
  - [ ] **T10.2 — postgres** — tier: standard; files: `crates/rupa-driver-postgres/src/{executor,portal,pool}.rs`; as T10.1; done when: `cargo nextest run -p rupa-driver-postgres` passes
  - [ ] **T10.3 — rusqlite** — tier: standard; files: `crates/rupa-driver-rusqlite/src/{executor,portal,pool}.rs`; as T10.1; done when: `cargo nextest run -p rupa-driver-rusqlite` passes
  - [ ] **T10.4 — mysql** — tier: standard; files: `crates/rupa-driver-mysql/src/{executor,portal,pool}.rs`; as T10.1; done when: `cargo nextest run -p rupa-driver-mysql` passes
  - [ ] **T10.5 — sqlx** — tier: standard; files: `crates/rupa-driver-sqlx/src/executor/{bind,connection}.rs`, `crates/rupa-driver-sqlx/src/{portal,pool}.rs`; as T10.1; done when: `cargo nextest run -p rupa-driver-sqlx` passes
  - [ ] **T10.6 — Conformance check** — tier: standard; depends on: T10.1, T10.2, T10.3, T10.4, T10.5; files: `crates/rupa-conformance/src/observed.rs` (new), `crates/rupa-conformance/src/lib.rs`, `crates/rupa-conformance/Cargo.toml`; done when: the check runs in each driver's conformance test, with a unique violation whose value must not appear
- [ ] **T11 — The `log` feature** (GENERAL-9, RUST-18) — depends on: T10; done when: `cargo check -p rupa --features log` and `cargo nextest run -p rupa-core --features log,sync,async` pass
  - [ ] **T11.1 — Records** — tier: standard; files: `Cargo.toml`, `crates/rupa-core/Cargo.toml`, `crates/rupa/Cargo.toml`, `.github/workflows/ci.yml`, `crates/rupa-core/src/observe/{mod,records}.rs`, `crates/rupa-core/src/observe/records/tests.rs` (new); `DEBUG` per statement and transaction, `WARN` for a slow or failed one, wired like T9.2; done when: tests with a small logger check levels, targets, and that no value appears
  - [ ] **T11.2 — Observability guide** — tier: junior; depends on: T11.1; files: `docs/observability.md` (new), `README.md` (feature table, `slow_statement` in the pool example), `crates/rupa-core/src/config/mod.rs` (the example in the module docs); covers features, targets, fields, the threshold and what is never emitted; done when: `cargo test --doc -p rupa -p rupa-core` passes
- [ ] **T12 — The `metrics` feature** (GENERAL-11) — depends on: T11; done when: `cargo check -p rupa --features metrics` and `cargo nextest run -p rupa-core --features metrics,sync,async` pass
  - [ ] **T12.1 — Statements and transactions** — tier: standard; files: `Cargo.toml`, `crates/rupa-core/Cargo.toml`, `crates/rupa/Cargo.toml`, `.github/workflows/ci.yml`, `crates/rupa-core/src/observe/{mod,meters}.rs`, `crates/rupa-core/src/observe/meters/tests.rs` (new); wired like T9.2 with `metrics = "0.25"`; done when: tests with a small local recorder check names, labels and outcomes
  - [ ] **T12.2 — Pool checkouts** — tier: standard; depends on: T12.1; files: `crates/rupa-core/src/observe/acquire.rs` (new), `crates/rupa-core/src/pool/{deadpool,r2d2}.rs`; also gives `tracing` and `log` an event for a timed-out checkout; done when: tests check the wait time and a timeout for both pool kinds
- [ ] **T13 — Cost and docs of all three** — depends on: T12; done when: both steps are done
  - [ ] **T13.1 — Prove they cost nothing when off** — tier: standard; files: `crates/rupa-bench/tests/allocs.rs`, `crates/rupa-bench/benches/execute.rs`; done when: no allocation pin changed, and the `execute` benchmark against the base branch, both results in the pull request, shows no change beyond noise
  - [ ] **T13.2 — Metrics in the guide** — tier: junior; files: `docs/observability.md`, `README.md`; adds: the table of metric names, types and labels, and the recorder the application installs; done when: `cargo test --doc -p rupa` passes
- [ ] **Review** — `workflow:review` passes on the whole change

## Deviations

T8.2: `docs/comparison.md` holds no literal of the sealed types, so the step leaves that file alone.

T8.4: the dependency is `aquifer = "0.1.0-pre.2"` instead of `0.1.0-pre.1`. The owner released it on 2026-12-24 while the plan was being built. Checked the same day: the derive, defaults and placeholders behave as with `pre.1`, driver options still refuse a boolean or number that arrives as text (so T8.3 stays), and the tree has no path back to rupa and no OpenSSL or RSA. It newly brings `upwell-format`, `upwell-live` and `upwell-secret`.

T8.3: dropped by the owner on 2026-12-24, and its unfinished edits were removed. Placeholders are for major values such as the URL, credentials and the pool size; boolean and number driver options have fixed defaults and are written as plain values. Its tick means "dropped", so that T8.4 can start.

The acceptance criterion on placeholders therefore covers the URL, the qualifier and `[pool]`. T8.4 tests placeholders there and not in the driver options, and T8.5 documents them for those values only.

T2.1: `insert(parent = ..)` also takes several columns, `insert(parent = (stack, key))`, for a child with a composite foreign key. The list form is the one `on = (stack, key)` of `#[query(upsert)]` uses. `#[id(generated)]` on a model is refused, since the entity says which columns are generated. `crates/rupa-macros/src/lib.rs` changed too: it registers `#[id]` as an attribute of the derive.

T8.4: the schema shows duration fields (`acquire_timeout` and the like) as aquifer traces `Duration` itself, a `{ secs, nanos }` table, although they are written as `"30s"`. Loading is not affected. The derive has no way to state a field's shape, so the fix belongs in aquifer. The `aquifer` feature is outside `full`, so CI names it for the test runs.

T2.2: the tests against SQLite are in `crates/rupa-driver-rusqlite/tests/model_writes.rs`, because rupa-macros has no SQLite among its dev-dependencies; T3.4 puts its test of the returned id there too. New public variant `KeyError::Missing`, for `.one(&model)` with an unset `#[id]`. `#[from(Base::column)]` counts as a column of the model's own table and is written; two fields holding one column are refused on a model that writes. The const helpers are in `crates/rupa-core/src/column/model_write.rs` (new).

T8, after the first review of `feat/330-config`: `PoolStatus::new` is removed, because it took three numbers that are easy to swap; the setters build it. SQLite's `journal_mode` becomes the enum `JournalMode`, in the config and in the rusqlite manager. `PoolStatus` moves to `pool/status.rs` and `DbConfig` to `config/db.rs`, with the same public paths. The aquifer schema marks `url` as secret and describes durations as text, and errors about config values no longer quote the value. Environment overrides of boolean and number driver options stay unsupported, and the docs say so.

T9, T11 and T12.2, decided by the user on 2026-12-24; this replaces "With both `tracing` and `log` on, both emit": there is one internal entry point for log output in `rupa_core::observe`, and nothing is ever emitted twice. Statements, slow or failed ones, transactions and timed-out checkouts all call it, and only it knows which crate is active. With `tracing` alone it emits a `tracing` event, with `log` alone a `log` record. With both it emits only the `tracing` event, and tracing's own `log` feature turns that into a `log` record as long as no `tracing` subscriber has been set. So `log` is the default, and an application that installs a subscriber gets `tracing` instead. The wiring is `log = ["dep:log", "tracing?/log"]` in rupa-core, never `log-always`. T9.1 designs the entry point for both crates and T11.1 adds the `log` side to it. Spans are created only once a subscriber has been set (`tracing::dispatcher::has_been_set()`), because tracing's `log` feature also writes records for spans, which would repeat the event. Tests, each in its own process where a global logger or subscriber is needed: `log` alone; `tracing` alone; both without a subscriber, giving one `log` record per event; both with a subscriber, giving one event and no record. The guide (T11.2) describes this instead of telling readers to pick one, and mentions that tracing's `log-always` feature, turned on by any other crate, makes tracing write to both.

T8, same review: `DurationError` loses its `text` and `unit` fields, and `DriverOptions::bool` no longer quotes the value, so no config error can show a secret that ended up in the wrong option. The `aquifer` feature is documented as unstable until aquifer is stable.

T9.1: `rupa_core::observe` is doc-hidden `pub`, since the driver crates call it. One internal trait, `Signals`, stands for whoever listens, and `emit` is the one entry point for log output; `spans.rs` (T9.3) and `records.rs` (T11.1) plug in there. `StatementInfo` is built with `StatementInfo::new(dialect, &statement, sql)`, so the operation always comes from the statement. "Slow" means at or above the threshold. A transaction whose commit fails is reported as `dropped`, and a panic in a sync call as cancelled. The module has more files than the task names: `signals`, `event`, `running` and `clock`.

T2, after the first review of `feat/345-model-flat-writes`: with `insert`, an `Option` key is only accepted where the entity marks the key generated, because SQLite stores an unset key as NULL and no read of the table works after that; `update` alone still takes one. `insert` and `update` that leave no column to write are compile errors. The `mod.rs` files of `read_model/{parse,expand,write}` hold declarations only, so the later steps put their code in leaf files beside them. For T3 and T4: a generic model with `insert(parent = ..)` has no impl yet to carry the key check, so the impl those steps add takes the bounds of `written_bounds(.., WriteKind::Insert)`; and a key that the parent itself supplies may not be an `Option` for now, which T4 can relax.

T3.1: an operation of the graph keeps its parts and builds its `Statement` when it starts, instead of owning a finished one whose key slots are filled in later. There are two traits for inserting: the public `InsertModel`, and the hidden `NestedInsert`, which every inserting model has; a model with `insert(parent = ..)` gets only the latter, so `insert::<E>().model(&child)` does not compile. Reading an id back is part of `IdValues` (`from_key`), so generic code needs no extra bound. Columns are read back only when something refers to them; an id the application supplied is returned as it was given. An update with nothing to set still checks that its row exists. A linked column always takes the parent's value: never set by an update, always part of its filter. For T4: update-then-insert needs a condition on an operation, and a parent-supplied `Option` key still fails with `NoKey`. For T5: `NotLinked` compares in Rust, as `#[loaded]` does.

T3, order: `.model(..)` (T3.3) returns `Write`, which T3.2 adds, so T3.3 starts after T3.2 and not beside it. T3.4 runs beside T3.2, and its test through `insert::<E>().model(&m)` is written with T3.3.

T3.2: the result of a write is read before the commit, so an id that can't be read rolls the write back. The async side uses `begin`, `commit` and `rollback` instead of the closure API, whose future is not known to be `Send` in generic code; the write's own error wins over that of its rollback, which stays owed by the connection. `Write` reuses the marker `Buffered` and needs a `Transactional` handle, so it runs on connections, pools, transactions and `Database`. A write of one statement gets no savepoint: inside an open PostgreSQL transaction its failure aborts that transaction, as for any other statement. The tests are in `exec/graph/tests/{mod,fake,runs,cancels}.rs` instead of one file, and `write.rs` is an extra file.

T3.4: `NestedInsert` of a model without `parent = ..` and `UpdateModel` go through the model's `Insertable` and `Updatable` impls. The separate check of a key under `parent = ..` is gone, since the impl now carries it, so `assert_insert_key` in rupa-core has no caller; T3.3 removes it. The variant `WriteError::NoKey` makes the compiler write `rupa::NoKey` where it wrote `NoKey`; T3.3 updates the expected output of `table_update_one` and `unkeyed_patch_needs_filter`.

T3.3: `update::<E>()` that already holds assignments or a filter refuses `.model(..)` with the new variant `WriteError::Combined`, before anything is sent, instead of dropping them; a key that `.one(..)` refused keeps its own error. The new test files of `.model(..)` are `builder/tests.rs`, the SQLite tests in `crates/rupa-driver-rusqlite/tests/model_writes.rs` and the ui case `model_write_not_insertable`. The facade exports `Write`, `WriteError`, `InsertModel` and `UpdateModel`. For T4: the note on `InsertModel` that points to `#[loaded(insert)]` is in that ui case's expected output, so check that it still reads right.

T4.3 also gets a flat `.model(..)` insert and update case on every driver, since MySQL's read-back of a generated key and PostgreSQL's `RETURNING` have not run on a real server before it (finding F33 of the write graph's review).

T4.1: a graph is a list of operations, each with an optional condition on what an earlier update found. New children that add only their own row share a multi-row insert, split when the statement is built. `delete` is one `DELETE` with `NOT (key IN ..)`, so the database compares the keys; a list too long for one statement, or a child model with joins, reads the keys first, so that a row an inner join hides is kept. A child is new only when a key column the database generates, and the parent does not supply, is `None`; every other `None` is `NoKey`, also for `update` without `insert`. A key part the parent supplies therefore stays a plain field, whose value is ignored. `insert` alone does nothing on update for a child whose key the application supplies, which T4.2 documents. The derive emits the hidden `KeyedModel` for every ungrouped model with `#[id]`. T4.3 also covers a composite key, `delete` on a child with an inner join, and an application's key that belongs to another parent.

T4.2: the child's `KeyedModel` says whether an unset key can mark a new row (`KEYS_MARK_NEW`), and the parent asserts it in a `const` located at `insert`, because the parent's derive can't see the child's fields; for a child that is a type parameter the check runs where its type is known. Updates of every model take their key from `KeyedModel`, so a read-only model with `#[id]` fields now needs each of them to be the key's type or an `Option` of it. An option on a field whose model lacks the `insert` or `update` that runs it is a compile error. The errors of `Insertable` and `Updatable` gained a note that points to `.model(..)`, which changed three existing expected outputs. `#[loaded]` has no `on` argument, so there is nothing to refuse there. An update that sets nothing on a model of only a key and lists stays refused.

T3.3, T4 and T6, decided by the user on 2026-12-24 after a review comment on #379; this replaces every `.model(&m)` in this plan: the normal methods write nested rows. `insert::<E>().value(&m)` and `.values(..)` and `update::<E>().one(&m)` give a `Write` for a model with nested rows, and exactly what they gave before for every other shape. `.model(..)` goes away, and `.returning_id()` gives a flat insert the generated id. Repository methods take nested models the same way. Which nested rows are written is still opted into per field. The change is made in `feat/345-write-graph`, and the branches above follow it.

T3.3 and T6.3, after a question of the user on 2026-12-24: a nested insert returns more than the id. It has the finishers of a flat insert, with the same meaning (`.returning_id()`, `.returning_one()`, `.returning_all()`, `.affected()`), built in `feat/345-write-graph`; without a finisher it gives the id. T6.3's `.returning()` is named `.returning_model()`, since `.returning()` already means rows of the entity: it reads the whole model back with its nested rows, for `.value(..)`, `.values(..)` and `.one(..)`.

T4.3: twelve cases in `crates/rupa-conformance/src/joins/writes/`, run by `run_writes`, which `run_transactions` calls, so every driver, the type-erased executor and `Database` get them. They have six tables of their own (`cart*`). The suite drives sync drivers through `Blocking`, which uses the async graph runner, so the sync runner (`exec/graph/sync.rs`) was tested only on SQLite and memory. The branch therefore also gets tests that write a graph with plain sync calls on PostgreSQL and MySQL. They are written when the branch moves to `.value(..)` and `.one(..)`.

T4, on the new API of `feat/345-write-graph` (2026-12-24): a model that writes `#[loaded]` rows has its own `InsertValue` and `UpdateValue` and is neither `Insertable` nor `Updatable`, so `insert::<E>().value(&m)`, which T4.2 wanted refused, compiles and writes the lists too. The compile-fail case `value_with_children` is therefore replaced by `model_loaded_apply_with_children`, since `.apply(..)` takes no such model. Updating a missing row through a model without written lists gives 0 affected rows, as for any `Updatable`; a model with written lists still gives `NotFound`. `.returning_one()` and `.returning_all()` refuse a graph that also deletes rows of the table they return. Plain sync writes run on PostgreSQL and MySQL (`loaded_writes_sync`). For T5: `insert_into` and `update_in` return the node of the base row; `try_update` puts only what follows that node under its condition, so a joined row added before the base row needs its own; a graph that updates rows of the base table through a join must not reach the assertion of `yield_rows`; `insert_child` batches only a child that adds one step.

T4, decided by the user on 2026-12-24 (Q40): a save does not move a nested row to another parent. This is documented now, and moves are supported in a follow-up issue.

T4, after its first review: a listed row whose key the database generated must be under its parent for `insert` without `update` too. It is looked up before the new rows are inserted, and one that is not there gives `WriteError::NotFound` and undoes the whole save. Before, `insert, delete` deleted a row moved from another list of the save and still returned `Ok`. The lookup is one query for each such row.

T5.1 to T5.3: the hidden trait `JoinTo` gets a constant `LINK`, the pairs of columns a declared relation joins by, so an impl of it written by hand no longer compiles. `NestedInsert` gets the constant `NEEDS_PARENT`, by which a joined model with `insert(parent = ..)` is refused at compile time. The check for missing insert fields also takes the links of joined inserts, since those fill the columns that refer to the joined rows. `insert` without `update` is not entirely "nothing" on update, as the table under "Nested fields" says: it writes nothing, but the joined row must still be the one the model's row refers to, else `WriteError::NotLinked`. A joined row held by two fields, or by a join and a list, is written each time and the last one wins; `delete` on a list keeps the rows that a written join holds. A model that writes a join is neither `Insertable` nor `Updatable`, as with written lists.

T5 (Q43), decided by the user on 2026-12-25: an update also inserts a joined row whose join has `insert` and whose key is `None`, and the model's row refers to it from then on. The row referred to before stays stored, and a join with `update` alone still refuses with `WriteError::NoKey`. The model's own row is updated first, then the new rows are inserted, then one more update refers to them, so nothing is added for a row that doesn't exist. A `delete` list of the joined table keeps the new row, and deletes the one referred to before if it lacks it, as any other row. A key column that refers to such a row, and a list with `update` whose rows insert what they join through the column the list fills, are compile errors.

T6.1 and T6.3: the hidden method of `DynConnection` takes a `Script`, the statements of a write behind an object-safe trait, instead of a `Graph` that hands values back, because `.returning_model()` reads and decodes the models before the commit. A model that its own joins leave out can't be read back: the new `WriteError::NotReadBack`, and the write is undone. `.value(&flat)` has `.returning_model()` too; `.one(&flat)` has not, which is a compile error. `.values(..)` of flat models refuses it at run time with `NotOneRow`, as `.returning_id()` does; whether that should give a `Vec` is asked in Q44.

T6.2: there is no `model` flag. Plain `insert` and `update` methods choose by the type of their value, so nested models are taken "the same way", as decided on 2026-12-24. An `insert` may return the row's id, for flat shapes too; ids of several are for nested models only, until Q44 is answered. An `update` of a nested model returns `()`, or the model with `returning`. A free `#[query]` function builds one statement and refuses both.

T6 is split over two pull requests, since it would be well over 1000 code lines in one: T6.1 and T6.3 are in `feat/345-returning-model`, on `feat/345-joined-writes`, and T6.2 and T7 stay in `feat/345-repository-model-writes`, on top of it.

T3.3, T6.1 and T6.2, decided by the user on 2026-12-25 (Q44) and 2026-12-26; this replaces every `.value(..)` and `.one(..)` of a write in this plan: `insert().values(..)` and `update().values(..)` are the only methods, and take one value or several through the traits `IntoInsertable` and `IntoUpdatable`. The compiler infers from the argument which entity it writes and whether it is one value or several, so `insert::<User>()` names the entity only when a type writes to more than one. One value gives one id or model, and several give a `Vec` in the order given, for flat values too. `WriteError::NotOneRow` and `WriteError::Combined` are gone: both are compile errors now. Several flat values that give back ids or models are one `INSERT` per row in one transaction, because no database promises the order of a multi-row `RETURNING`; `.returning_all()` and `.returning()` of flat values stay one statement and promise no order. Several flat updates give the number of rows they matched, and a missing row counts as none, as for one flat value. `.set(..)`, `.apply(..)` and `.filter(..)` go after `.values(..)`. A free `#[query(update)]` function still takes one value only.

Q44 is built in a branch of its own on top of the stack, `feat/345-one-write-method`. Below it are two branches this plan does not name, `refactor/345-tidy-core` and `refactor/345-tidy-model-writes`: the tidying that the reviews of the lower branches put off, which moves code and changes no behaviour.
