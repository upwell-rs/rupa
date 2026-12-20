# Breaking changes before 0.1

**Branch:** feat/267-typed-dsl-errors
**Issue:** #267, #243, #219, #286

## Goal

Make every public API break that 0.1 still needs, so the schema generator (#219) and the rest of the
0.1 work can land later without one. This is step 2 of the candidate plan on #139; the owner approved
its decisions on 2026-12-19.

## Acceptance criteria

- `DslError` has no string variant. Wrong argument types and failed evaluations are typed, carry
  their source, and never print the argument's value (#267).
- `connection::complete_now(&conn, query)` is documented public API, and `Execute` is sealed with a
  hidden supertrait that `rupa-migrate` can still implement (#243).
- `ApplyOptions` is `#[non_exhaustive]` and is built with `const` methods, also in a `const` item.
- Tables and columns can carry a comment, and a plan can change or remove one. PostgreSQL and MySQL
  store it; SQLite accepts the plan and stores nothing. Every checksum digest pinned today is
  unchanged (#219, types only).
- `raw().ident(..)` quotes a run-time name for the dialect. `raw().sql_unchecked(..)` takes run-time
  SQL text. Neither adds an entry to the render cache or a driver's statement cache (#286).

## Approach

**`DslError` (#267).** `Other(String)` is replaced by two variants:

```rust
Argument { function: &'static str, index: usize, expected: SqlType, got: SqlType },
Eval { function: &'static str, #[source] source: Arc<dyn std::error::Error + Send + Sync> },
```

`Arc`, because `DslError` is `Clone`. `DslError::argument(function, index, expected, &Value)` and
`DslError::eval(function, source: impl Into<Box<dyn Error + Send + Sync>>)` build them. `index` counts
from 0; the message counts from 1. `sem::like` returns a typed `sem::LikeError` instead of a `String`,
and `MemoryError` gets a variant that holds it.

**Execution (#243).** `complete_now` already exists and is hidden; it becomes documented. The trait
method of the same name stays hidden. `Execute<E, M>` gets the supertrait
`exec::sealed::Sealed<E, M>`, `#[doc(hidden)]`, implemented beside each of the four existing impls
with the same bounds.

**`ApplyOptions`.** `#[non_exhaustive]`, plus `const fn new()`, `order(Order)`, `through(Version)` and
`init(Init)`. `DEFAULT` stays. The fields stay public for reading.

**Comments (#219).** `Table`, `ColumnDef` and `SchemaOp` stay exhaustive, so a new field breaks the
checksum encoder at compile time. That is the approved exception to the non-exhaustive rule.

```rust
Table     { .., pub comment: Option<&'static str> }   // Table::comment(text)
ColumnDef { .., pub comment: Option<&'static str> }   // ColumnDef::comment(text), const
SchemaOp::CommentTable  { table: TableRef, comment: Option<&'static str> }
SchemaOp::CommentColumn { table: TableRef, column: ColumnDef }
// Plan::comment_table(table, comment), Plan::comment_column(table, column)
```

| | Create table, add column | `CommentTable` | `CommentColumn` |
|---|---|---|---|
| PostgreSQL | the statement, then `; COMMENT ON ..` per comment | `COMMENT ON TABLE .. IS '..'` or `IS NULL` | `COMMENT ON COLUMN .. IS ..` |
| MySQL | inline `COMMENT '..'` | `ALTER TABLE .. COMMENT = '..'` (`''` removes) | `ALTER TABLE .. MODIFY COLUMN <definition> COMMENT '..'` |
| SQLite | no comment written | a fixed SQL comment, so nothing runs | the same |

- `CommentColumn` carries the whole `ColumnDef` because MySQL can only change a column's comment by
  restating the column. The definition must match the existing column: on MySQL a different type,
  nullability or default is applied too, and attributes `ColumnDef` cannot express (a collation,
  `ON UPDATE`) are lost. The docs say so. `UNIQUE` and the length check are left out of `MODIFY`,
  since MySQL would add each a second time. PostgreSQL reads only the name and comment.
- `render_schema` now returns one script instead of one statement. Runners already validate and run
  it as a script. Under the nontransactional policy PostgreSQL runs the statements one by one.
- Comment text is written as a checked literal, like a default. Text with NUL, or with a backslash on
  MySQL, is refused with a new typed `SchemaError::Comment`, as defaults already are.
- Checksums: comments are appended after everything else in the record, tagged, and only when present.
  In a table that is the table's comment and each commented column's position and text.

**Raw SQL (#286).** `RawPart` gets `Ident(Cow<'static, str>)` and `Unchecked(Cow<'static, str>)`. Both
builder methods take `impl Into<Cow<'static, str>>`. `ident` quotes one name; a qualified name is
`.ident(schema).sql(".").ident(table)`. An empty name or one with NUL is refused at render with a new
typed `RenderError` variant.

`render_cached` renders a statement holding either part, at any depth, without storing it, and counts
it as bypassed. `CachedSql` becomes `#[non_exhaustive]` and gets `reusable: bool`, false for those.
When it is false, drivers prepare without keeping the statement:

| Driver | How |
|---|---|
| `rupa-driver-postgres`, `rupa-driver-tokio-postgres` | skip the `StatementCache` lookup and insert |
| `rupa-driver-rusqlite` | `prepare` instead of `prepare_cached`, cursors included |
| `rupa-driver-mysql` | `prep`, execute, then `close`, which drops it from the crate's cache, also after an error |
| `rupa-driver-sqlx` | `.persistent(false)` |

Outside `raw()`, every non-value string in the IR stays `&'static str`. The IR docs name this exception.

**Order.** One linear stack, each branch built on the one below. Each breaking commit carries a
`BREAKING CHANGE:` footer. `Closes` does not fire on `release/stable-api`, so #267, #243 and #286 are
closed by hand after merge; #219 stays open for the generator.

**Checks.** At most two cargo runs at once on this machine, through
`/home/tosic-killer/.claude/projects/-home-tosic-killer-dev-upwell-rs-rupa/memory/checkpoints/cargo-slot.sh <command>`,
each worktree with its own target directory. Per branch: `cargo fmt --all --check`;
`cargo clippy --workspace --all-targets --all-features -- -D warnings`;
`RUSTDOCFLAGS="-D warnings" cargo doc --workspace --no-deps --features rupa/full,rupa/tls-rustls`;
`cargo nextest run --profile ci --workspace --features rupa/full`;
`cargo test --doc --workspace --features rupa/full`. CI also runs the feature matrix and the oldest
servers. About 500–1000 code lines per pull request, without docs and tests, with the count in its body.

## Rules check

- GENERAL-2, GENERAL-3, RUST-9 — no string errors remain in `DslError` or `sem::like`; sources are kept.
- GENERAL-4 — the MySQL driver closes an unkept statement on the error path too.
- GENERAL-7 — `sql_unchecked` is the named exception, approved by the owner; `ident` escapes, comments
  are checked literals, and the docs say to bind values and never pass user input.
- GENERAL-14, RUST-3 — no comments in bodies; tests in `tests.rs` files.
- GENERAL-18 — each behaviour below has a test.
- GENERAL-21 — breaking changes decided by the owner for the unreleased 0.1; checksums are kept.
- RUST-15 — `ApplyOptions` and `CachedSql` become non-exhaustive; the schema types are the approved
  exception.

## Stacks

- **Stack 1**: base `release/stable-api`
  1. `feat/267-typed-dsl-errors`: T1
  2. `feat/243-execute-api`: T2, T3
  3. `feat/219-schema-comments`: T4
  4. `feat/286-raw-runtime-sql`: T5

## Files to touch

- `crates/rupa-core/src/`: `error.rs`, `sem.rs`, `exec/`, `connection/mod.rs`, `schema/`,
  `builder/raw.rs`, `ir/`
- `crates/rupa-dsl-std/src/lib.rs`, `crates/rupa-driver-memory/src/`
- `crates/rupa-sql/src/`: `ddl/`, `cache/`, `writer/`, `lib.rs`
- `crates/rupa-migrate/src/`: `options.rs`, `plan.rs`, `catalog/encode/`, `runner/mod.rs`,
  `commands/cli/args.rs`, and tests
- `crates/rupa-driver-{postgres,tokio-postgres,rusqlite,mysql,sqlx}/src/`
- `crates/rupa-conformance/src/`, `crates/rupa/src/lib.rs`, `examples/migrations/db/tests/migrations.rs`
- `docs/migrations.md`, `docs/architecture.md`, `docs/design/caching.md`, crate READMEs

## Open questions

None

## Tasks

- [x] **T1 — Typed `DslError`** — tier: standard; files: `crates/rupa-core/src/error.rs`,
  `crates/rupa-core/src/error/tests.rs`, `crates/rupa-core/src/sem.rs`, `crates/rupa-dsl-std/src/lib.rs`,
  `crates/rupa-dsl-std/tests/std.rs`, `crates/rupa-driver-memory/src/error.rs`,
  `crates/rupa-driver-memory/src/eval.rs`, `crates/rupa-conformance/src/lib.rs`,
  `crates/rupa-migrate/src/catalog/tests/lowering.rs`, `crates/rupa/examples/tour.rs`,
  `crates/rupa-macros/tests/dsl.rs`; rules: GENERAL-3, RUST-9; tests: `lower` evaluated on an integer →
  `Argument { index: 0, expected: Text, got: I64 }` whose message lacks the value, `ilike` with a
  pattern ending in `\` → `Eval` whose source downcasts to `LikeError`, a custom eval error keeps its
  source through `DatabaseError`; `lowering.rs` keeps proving that a reworded refusal leaves the
  checksum unchanged; done when: `git grep "DslError::Other"` finds nothing and the branch checks pass
- [x] **T2 — Public `complete_now` and sealed `Execute`** — tier: standard;
  files: `crates/rupa-core/src/exec/`, `crates/rupa-core/src/connection/mod.rs`,
  `crates/rupa-core/src/sync.rs`, `crates/rupa/src/lib.rs`, `crates/rupa-migrate/src/runner/mod.rs`,
  `crates/rupa-core/tests/ui/`, `docs/architecture.md`; also re-export `complete_now` from
  `rupa_core::sync`, so it is `rupa::sync::complete_now`; rules: RUST-15, RUST-16; tests: a query with
  a non-`Send` result completes through the public path, a trybuild case shows a foreign `Execute` impl
  fails, existing diagnostics for a wrong mode still lead with the `on_unimplemented` message;
  done when: the branch checks pass, and `cargo check -p rupa` passes with `sync` only and `async` only
- [x] **T3 — `ApplyOptions` builders** — tier: junior; files: `crates/rupa-migrate/src/options.rs`,
  `crates/rupa-migrate/src/commands/tests/cli.rs`, `crates/rupa-migrate/src/status/tests/coverage.rs`,
  `crates/rupa-migrate/src/status/tests/mod.rs`, `crates/rupa-migrate/README.md`,
  `crates/rupa-conformance/src/migrations/cases/support.rs`,
  `examples/migrations/db/tests/migrations.rs`, `docs/migrations.md`;
  copy: `crates/rupa-core/src/schema/build.rs` `ColumnDef::nullable`; adds: `#[non_exhaustive]` on
  `ApplyOptions`, `pub const fn new() -> Self` returning `Self::DEFAULT`,
  `pub const fn order(mut self, order: Order) -> Self`,
  `pub const fn through(mut self, version: Version) -> Self` setting `Some(version)`,
  `pub const fn init(mut self, init: Init) -> Self`, each with a doc line; replace every
  `ApplyOptions { .. }` literal in the listed files with the builders, and leave the one in
  `commands/cli/args.rs`, which sets every field inside the crate; in `docs/migrations.md` and the
  README show `ApplyOptions::new().order(Order::AllowLate)` and
  `ApplyOptions::new().init(Init::FullReplay)`; tests: the `const` items in `support.rs` and the example
  compile with the builders; done when: `cargo nextest run -p rupa-migrate --all-features` passes and
  `cargo check --workspace --all-targets --features rupa/full` passes
- [x] **T4 — Schema comments** — done when: the branch checks pass, with no pinned digest changed
  - [x] **T4.1 — Types, rendering and checksums** — tier: senior; files: `crates/rupa-core/src/schema/`,
    `crates/rupa-sql/src/ddl/`, `crates/rupa-migrate/src/plan.rs`, `crates/rupa-migrate/src/catalog/`;
    senior because the types, the renderer and the encoder only compile together and the encoding is
    permanent; tests: every cell of the table above, quotes and backslashes, NUL refused,
    `CommentColumn` on a `unique` and on a `Binary(16)` column adds neither on MySQL, schema-qualified
    tables, existing pinned digests untouched, new pinned digests for a commented table, column and both
    operations, and different digests for the same text on the table, on column 0 and on column 1;
    done when: `cargo nextest run -p rupa-core -p rupa-sql -p rupa-migrate --all-features` passes
  - [x] **T4.2 — Real databases and docs** — tier: standard; depends on: T4.1;
    files: `crates/rupa-conformance/src/migrations/`, `crates/rupa-driver-*/tests/migrations/`,
    `docs/migrations.md`; copy: `crates/rupa-conformance/src/migrations/cases/constraints.rs` and its
    fixture; tests: a plan that creates commented tables, adds a commented column, changes and removes
    comments runs on every migration driver in each of its modes; PostgreSQL and MySQL report the
    comments from their catalogs, and the MySQL column keeps its type, nullability, default, one unique
    index and one check; SQLite applies the same plan; docs: a "Comments" section under "Schema
    operations" with the MySQL restatement warning; done when: the migration suites of all five SQL
    drivers pass
- [x] **T5 — Run-time text in `raw()`** — done when: the branch checks pass
  - [x] **T5.1 — IR, builder, rendering and render cache** — tier: senior; files: `crates/rupa-core/src/ir/`,
    `crates/rupa-core/src/builder/raw.rs`, `crates/rupa-sql/src/cache/`, `crates/rupa-sql/src/writer/`,
    `crates/rupa-sql/src/lib.rs`, `crates/rupa-sql/tests/cache.rs`, `crates/rupa-sql/tests/dialects.rs`,
    `docs/architecture.md`, `docs/design/caching.md`; senior because it changes the injection invariant
    and the cache key; tests: a name holding the quote character on each dialect, empty and NUL names
    refused, binds before and after run-time text keep their order, 100 distinct run-time statements
    leave `entries` unchanged and raise `bypassed` by 100, also when nested in a typed select's subquery
    and beside a DSL call, static raw SQL is still cached; done when:
    `cargo nextest run -p rupa-core -p rupa-sql --all-features` passes
  - [x] **T5.2 — PostgreSQL drivers** — tier: standard; depends on: T5.1;
    files: `crates/rupa-driver-postgres/`, `crates/rupa-driver-tokio-postgres/`; tests:
    `statement_cache().len()` is unchanged after several run-time statements, buffered and streamed;
    done when: both crates' suites pass
  - [x] **T5.3 — SQLite and MySQL drivers** — tier: standard; depends on: T5.1;
    files: `crates/rupa-driver-rusqlite/`, `crates/rupa-driver-mysql/`; tests: on MySQL, the connection's
    open prepared statements do not grow after run-time statements that succeed, that fail and that are
    streamed and dropped early; rusqlite runs them buffered and streamed, and its unkept path is covered
    by a test; done when: both crates' suites pass
  - [x] **T5.4 — sqlx driver** — tier: standard; depends on: T5.1; files: `crates/rupa-driver-sqlx/`;
    tests: `cached_statements_size()` is unchanged on PostgreSQL, MySQL and SQLite, buffered and
    streamed; done when: the crate's suite passes with all features
  - [x] **T5.5 — Conformance** — tier: standard; depends on: T5.2, T5.3, T5.4;
    files: `crates/rupa-conformance/src/`; tests: one shared case that reads a table named at run time,
    with a quote character in its name, and filters with `sql_unchecked` and a bound value, on every SQL
    driver; the memory backend still refuses raw SQL; done when: the conformance suites of all five SQL
    drivers pass
- [ ] **Review** — `workflow:review` passes on each branch against its base

## Deviations

- **T1:** `DslError::Eval` holds its source in the crate's existing `Shared<dyn Error + Send + Sync>`
  instead of a bare `Arc`. With a bare `Arc`, `source()` returns the `Arc`, so a caller cannot downcast
  to the original error.
- **T5.1:** the cache and dialect tests are in the new `crates/rupa-sql/tests/run_time_text.rs`, since
  `cache.rs` would have grown well past 400 lines. `CachedSql::reusable` is set by the writer, so it is
  also right when the render cache is off. A `StaticQuery` built from run-time text is prepared and kept
  like static SQL by the drivers that implement `execute_bound` (rusqlite, postgres, tokio-postgres): its
  text is fixed at first use, so it takes one entry per dialect. The sqlx and mysql drivers use the
  default `execute_bound`, which runs it like any other statement, so there it is prepared for each run.
- **T5.1, after review:** `CachedSql` has `keep: Keep` (`Keep::Cached`, `Keep::Once`) instead of
  `reusable: bool`. Every driver turned the flag into the same two-way choice, so rupa-sql now exports
  that type.
- **T5.1, after review:** names chosen at run time are written in backticks on SQLite. SQLite reads a
  double-quoted name that matches no column as a string, so a misspelled column in a `DELETE` condition
  deleted every row. `RawPart` is documented as exhaustive on purpose, like `SchemaOp`.
- **T5, MySQL:** the `mysql` crate has no prepare that bypasses its statement cache, so a run-time
  statement takes one slot while it runs and can push one entry out of a full cache. The docs say so.
- **Tidying pass:** this branch also splits the long modules that the reviews of the stack named, in
  commits of their own that only move code.
