# Benchmarks

Criterion benchmarks live in [`crates/rupa-bench`](../crates/rupa-bench)
(not published). They measure rupa's own cost: building and rendering
queries, the executor and repository layers, pools, and type erasure.

What the numbers are aiming for, and the rules a hot-path change follows,
are in [`design/performance.md`](design/performance.md): the default path
does no more work than hand-written driver code.

```sh
cargo bench -p rupa-bench                               # everything except Postgres
cargo bench -p rupa-bench --bench execute -- sqlite     # one group (a regex filter)
cargo bench -p rupa-bench -- --quick                    # fast and rough
```

## Suites

| bench | measures | needs |
|---|---|---|
| `build_render` | building queries; rendering them for Postgres, MySQL and SQLite, uncached (`render`) and through the render cache (`render_cached`) | nothing |
| `execute` | in-memory and SQLite round trips through each layer; pool checkout and owned transactions | nothing (SQLite runs in memory) |
| `postgres` | real round trips: rupa vs the raw tokio-postgres client vs a repository over `Database` | a server: [Servers](#servers) (skipped without one) |
| `drivers` | every driver on the same workloads, in a tokio task (`async/..`) and from plain threads (`sync/..`) | servers: [Servers](#servers); without them, testcontainers |
| `allocs` | heap allocations (and bytes) per call, not time; see [Allocations per call](#allocations-per-call) | nothing; the Postgres cases need a Postgres server ([Servers](#servers)) |

The `execute` and `postgres` groups compare one lookup through each layer,
so the difference between two rows is the overhead of one layer:

- `executor`: the driver's executor, statically dispatched;
- `repo_shared`: an `Arc<dyn Users>` repository over one shared executor;
- `repo_database`: the same repository over a pooled, type-erased
  `Database` (what `rupa::connect` returns);
- `raw_client` (Postgres only): tokio-postgres with a prepared statement.

## Servers

`postgres`, `drivers` and the Postgres cases of `allocs` need real servers.
Start small throwaway ones from the repository root, and remove them with
their data when done:

```sh
podman-compose up -d      # or: docker compose up -d
podman-compose down -v
```

`compose.yaml` starts PostgreSQL on `127.0.0.1:15432` and MySQL on
`127.0.0.1:13306`, with the data in memory, on the image versions the tests
use (`RUPA_TEST_POSTGRES` and `RUPA_TEST_MYSQL` override them, as for the
tests). The ports are not the standard ones on purpose, and the database is
named `rupa_bench`, which only this file creates: **the `postgres` and
`drivers` benches drop and recreate a `users` table, `allocs` a `members`
table**, and a default must never reach a database someone uses. A bench waits
up to 60 seconds for a server that is still starting or does not answer, but
stops at once when it answers with an unknown database, a refused login or an
account without access to the database; a server started from an older
`compose.yaml` needs `podman-compose down -v` and `up -d`.

Each bench picks a server in this order:

1. `RUPA_BENCH_POSTGRES_URL` / `RUPA_BENCH_MYSQL_URL`, when set. A server
   that cannot be reached is then an error; a value that is not valid Unicode
   is too.
2. The compose server, when something answers on its port.
3. `drivers` only: a testcontainer of its own. `allocs` and `postgres` skip
   with a note on stderr that names `podman-compose up -d` and the variable.

## Tracking changes

Criterion compares each run with the previous one on the same machine. To
compare a change against `master`:

```sh
git checkout master && cargo bench -p rupa-bench -- --save-baseline master
git checkout my-branch && cargo bench -p rupa-bench -- --baseline master
```

CI runs `build_render` and `execute` in `--quick` mode on every push to
`master` and keeps `target/criterion` as a build artifact. Shared runners
are noisy, so that history catches large regressions; judge small ones
locally against a baseline. The same job prints the `allocs` table to its
summary, and the test job pins those counts (see below).

## First results

2026-10-03, `--quick`, Windows 11, Rust 1.99, release profile. Medians:

| benchmark | time |
|---|---|
| build `get_by_id` / `select_filtered_page` / `insert_100` | 175 ns / 556 ns / 40.7 µs |
| render `get_by_id` (any dialect) | ~340 ns |
| render `select_filtered_page` (Postgres / SQLite / MySQL) | 0.87 / 1.17 / 1.45 µs |
| render `insert_100` | 30–35 µs |
| SQLite `get_by_id`: `executor` / `repo_shared` / `repo_database` | 2.05 / 2.11 / 2.67 µs |
| SQLite insert in a rolled-back transaction | 4.5 µs |
| pool checkout + return: `SqlitePool` / `Database` | 211 / 299 ns |
| pool `begin` + `rollback`: `SqlitePool` / `Database` | 0.85 / 1.04 µs |
| memory `get_by_id` (1000 rows, full scan) | 39.8 µs |
| memory insert in a rolled-back transaction | 942 µs |

What they said, at the time:

- **Rendering was the biggest fixed cost** in a cached SQLite lookup (~350 ns
  of ~2 µs). Since cached by shape; see "Render cache" below.
- **Repositories are nearly free** (+60 ns), and a pooled, erased `Database`
  adds ~0.6 µs per call (checkout, boxing, dynamic dispatch). That is noise
  next to a network round trip.
- **The memory backend is a test backend.** Lookups scan, and transactions
  snapshot every table.

## Render cache

2026-10-17, `--quick`, same machine and session (this day's machine was ~20%
slower across the board than the first results, so compare within the
table):

| benchmark | `render` | `render_cached` |
|---|---|---|
| `get_by_id`, Postgres / MySQL / SQLite | 387 / 452 / 417 ns | 190 / 164 / 163 ns |
| `select_filtered_page`, Postgres / MySQL / SQLite | 1.09 / 1.80 / 1.49 µs | 342 / 340 / 348 ns |
| `insert_100` | 36–50 µs | 33–35 µs |
| SQLite `get_by_id`, end to end | 2.33 µs (`executor_render_uncached`) | 2.18 µs (`executor`) |

See [`design/caching.md`](design/caching.md) for what is cached and why
values never are.


## Drivers

2026-10-17, Windows 11, 12 tokio workers, pool of 8, all through
`Database` + an `Arc<dyn Users>` repository. Postgres 17 and MySQL 8 run in
Docker Desktop. Medians from two runs:

| workload | postgres | sqlx-postgres | postgres-sync¹ | mysql (in tokio / sync) | sqlx-mysql | sqlite (in tokio / sync) | sqlx-sqlite |
|---|---|---|---|---|---|---|---|
| `get_by_id` | 391–398 µs | 447 µs² | 494–542 µs | 394–603 / 459–649 µs | 547–633 µs | 6.1–8.3 / 5.7–6.4 µs | 26.5–37.3 µs |
| `active_100` | 542 µs | 570 µs | 605 µs | 653 / 604 µs | 638 µs | 115 / 123 µs | 282 µs |
| `insert_rollback` | 1.13 ms | 1.03 ms | 1.14 ms | 6.83 / 6.91 ms³ | 6.89 ms | 18.6 / 18.7 µs | 108 µs |
| `concurrent_64` (lookups/s) | 9.8–10.5 K | 6.6–10.8 K | 3.0 K⁴ | 2.5–9.8 K / 6.2 K | 9.1–9.7 K | 290–354 K / 609 K | 152–185 K |

1. Sync only: the `postgres` crate drives its own runtime and panics inside
   tokio's ("Cannot start a runtime from within a runtime"), so it can't
   serve async code at all.
2. The first run measured 1.0 ms with a wide interval; the rerun 447 µs.
3. The same for every MySQL driver, so it's the server (InnoDB undo on
   rollback), not the driver.
4. 8 OS threads × 8 lookups, threads created once per sample.

What the numbers support:

- **Networked databases: the round trip dominates.** Through Docker
  Desktop it costs ~400 µs, and results vary 2–4× between runs under
  concurrency. Driver differences (a few to tens of µs of CPU) are below
  that noise, so these runs can't rank tokio-postgres against sqlx-postgres,
  or mysql against sqlx-mysql, on speed. Comparing those needs a native
  server on Linux.
- **SQLite: rusqlite is 3–6× faster than sqlx-sqlite per statement.** That
  holds for lookups, decoding 100 rows and writes. sqlx hands every
  statement to a per-connection worker thread and back, which costs
  ~20–30 µs. It also wins on concurrent throughput, even through `Blocking`
  inside tokio.
- **Sync drivers inside tokio block a worker for the whole statement.**
  For SQLite that is ~6 µs and doesn't show. For a networked database it is
  the round trip, and with more concurrent requests than workers, tasks wait
  behind blocked workers. That likely explains the wide `concurrent_64`
  spread for `mysql` in tokio. The benchmark doesn't measure the delay this
  causes other tasks.

## Cleanup pass

2026-10-18, `--quick`, macOS (Apple silicon), Rust 1.99, the same session
before and after. The pass swapped the hand-rolled LRU for `hashlink`, split
the core into sync / `async` / `dynamic` modules, made rusqlite bind text and
blobs without copying, and moved shared pool and error code into macros.
Criterion reported no regression (34 benchmarks unchanged within noise, one
improved):

| benchmark | before | after |
|---|---|---|
| render `get_by_id`, Postgres / MySQL / SQLite | 271 / 262 / 258 ns | 270 / 264 / 260 ns |
| render_cached `get_by_id`, Postgres / MySQL / SQLite | 135 / 128 / 129 ns | 135 / 128 / 126 ns |
| render_cached `select_filtered_page` (any dialect) | 266–277 ns | 268–271 ns |
| render vs render_cached `insert_100` | 20–26 µs / 21 µs | 21–26 µs / 21 µs |
| SQLite `get_by_id`: `executor` / `repo_shared` / `repo_database` | 1.31 / 1.37 / 1.62 µs | 1.33 / 1.41 / 1.65 µs |
| pool checkout + return: `SqlitePool` / `Database` | 154 / 200 ns | 143 / 197 ns |

What they say:

- **The render cache pays off** for typical statements: 2× for a lookup and
  2.6–4× for a filtered page. It gains nothing for large multi-row inserts:
  shaping clones every bound value, which costs as much as rendering. Binding
  borrowed values on a hit is the next step there.
- **The `hashlink` LRU is as fast as the custom one** on the hit path (the
  lookup is a hash and a pointer relink either way).
- **Static dispatch is the cheap path.** A repository over a typed pool adds
  ~70 ns to a SQLite lookup; the erased `Database` (feature `dynamic`) adds
  another ~0.25 µs.

## Allocations per call

The `allocs` bench counts heap allocations instead of time, so its numbers
are exact and the same on every run and machine with the same toolchain:

```sh
cargo bench -p rupa-bench --bench allocs             # every case without a server
cargo bench -p rupa-bench --bench allocs -- sqlite   # cases whose name contains "sqlite"
podman-compose up -d                                  # adds the Postgres cases
cargo bench -p rupa-bench --bench allocs -- postgres
```

The cases that need no server print first; a Postgres server that refuses then
ends the run with a failure code.

Method:

- A counting global allocator (`rupa_bench::allocs::CountingAlloc`)
  forwards to the system allocator. Only the `allocs` bench and its test
  install it, so the timing benches are unaffected.
- It counts `alloc`, `alloc_zeroed` and `realloc` calls, and the bytes they
  request, on the measuring thread only. Other threads (r2d2's reaper, the
  test harness) can't make a count vary.
- Each case runs 100 unmeasured calls first, to fill the render cache,
  prepared statements and thread-local buffers. Then it counts 10,000 warm
  calls. A count is per call only if every call allocated the same number.
  Otherwise the table shows the mean with decimals, which means something
  is amortized, such as a buffer that grows now and then.
- Async cases poll their future once with a no-op waker, which allocates
  nothing itself (`pollster::block_on` allocates per call). SQLite runs
  through `Blocking` and the memory backend never waits. Postgres runs on a
  current-thread tokio runtime, so the connection task's allocations land
  on the measuring thread.
- The model is `Member { id: i64, email: String, nick: String }`, 100 rows,
  looked up by id and by `email == $email && nick == $nick`. The caller
  borrows the email and nick, so the caller allocates nothing per call.
  `Handle { name: String, member: i64 }` is looked up by its text id with a
  `&str` key, and `Seat { team: i64, handle: String, member: i64 }` by its
  composite id `(team, handle)` with an `(i64, &str)` key.
- The decode case is `FromRow` over a buffered `Vec<Value>` row (no driver).
  Its two allocations are the two `String`s it clones out of the row.

`tests/allocs.rs` pins every case that needs no server, exactly. If a change
adds or removes an allocation on one of these paths, `cargo nextest run -p
rupa-bench` fails, names the cases and says what to update. The pins are
exact, not upper bounds: the counts are deterministic, and a drop is a
result to record, so it shouldn't go stale unnoticed. Debug and release
builds count the same today. The nightly CI job skips the pins, as it skips
the trybuild snapshots, because a newer std may allocate differently.

2026-11-29, Linux, Rust 1.100, release profile, SQLite in memory through the
sync driver, 10k warm calls. The "1.99" column is the baseline from
upwell-rs/rupa#37 (Rust 1.99; that harness isn't in the repository, so its
model and setup may differ). Re-run 2026-12-01 for upwell-rs/rupa#26: every count is
unchanged, and the `Arc<dyn>` rows' bytes had grown since the first run
(72 B more per call on SQLite, 152 B on memory). Re-run 2026-12-04 for
upwell-rs/rupa#166, which added the two executor cases (`Blocking` and
`AsyncMemoryDb`); the bytes below are from that run. Every count is as
pinned in `tests/allocs.rs`. Most rows' bytes had grown again before #166;
what #166 itself changed is in [its section](#executorrun-166). The
repository rows are from the re-run for upwell-rs/rupa#36, whose changes
are in [their own section](#statements-built-once-36), the write rows
from upwell-rs/rupa#259 in [theirs](#writes-built-once-259). Since
upwell-rs/rupa#219 a `Value` holds its bytes as `bytes::Bytes` and is 40 bytes instead
of 32: a re-run on 2026-12-21 counted the same allocations in every row, and 16
to 64 B more per call in the rows that build one:

| case | allocations | bytes | 1.99 |
|---|---|---|---|
| build `get::<Member>(&id)` (1 int param) | 4 | 512 | 3 |
| build `get::<Handle>("handle42")` (`String` id, `&str` key) | 5 | 424 | - |
| build `get::<Handle>(&"handle42".to_owned())` (the caller's `String` before #85) | 6 | 432 | - |
| build `get::<Seat>(&(2, "handle42"))` (composite id, `(i64, &str)` key) | 9 | 936 | - |
| build `email == $e && nick == $n` (2 text params) | 9 | 890 | 9 |
| render, uncached: `get_by_id` / `email_and_nick` | 5 / 8 | 248 / 402 | 8 |
| render, through the render cache: `get_by_id` / `email_and_nick` | 1 / 3 | 128 / 154 | - |
| decode a `Member` row (2 `String`s) | 2 | 26 | 2 |
| pool checkout + return: `SqlitePool` | 0 | 0 | 0 |
| pool checkout + return: `Database` over `Blocking(SqlitePool)` | 2 | 936 | - |
| `begin` + `rollback` on that `Database` | 6 | 677 | - |
| SQLite `get_by_id`, `SqliteExecutor` | 13 | 1052 | - |
| SQLite `get_by_id`, `Blocking(SqliteExecutor)` (async) | 13 | 1052 | - |
| SQLite `get` by a composite id, `SqliteExecutor` | 17 | 1464 | - |
| SQLite sync repository `by_id` (over the pool) | 8 | 412 | 12 |
| SQLite sync repository `by_name(&str)` (`String` id) | 6 | 368 | - |
| SQLite sync repository `email == $e && nick == $n` | 8 | 428 | 20 |
| SQLite sync repository `insert` of one row (`Note`, generated id) | 1 | 72 | - |
| SQLite sync repository `update` of a whole `Member` row by id | 1 | 80 | - |
| SQLite sync repository `update` by a patch setting every column | 1 | 64 | - |
| SQLite `Arc<dyn Trait>` async repository `by_id`: over the pool / over `Database` | 9 / 10 | 748 / 892 | - |
| SQLite `Arc<dyn Trait>` over `Database`, `email == $e && nick == $n` | 10 | 860 | - |
| memory, `get_by_id` on the async executor `AsyncMemoryDb` | 15 | 976 | - |
| memory, async repository, inherent `impl Future` on the concrete type (1 row) | 14 | 944 | 12 |
| memory, async repository, `Arc<dyn>` + `RepoFuture` (1 row) | 15 | 2576 | 13 |
| memory, `Arc<dyn>`, `by_id` over 100 rows | 114 | 5748 | - |

The same cases on Postgres 17 (`postgres:17-alpine` in rootless podman on
the same machine, tokio-postgres, a pool of 2). These aren't pinned in CI:
they need a server, and the reads they make depend on how the socket
delivers bytes. Two runs printed the same table:

| case | allocations | bytes |
|---|---|---|
| pool checkout + return: `PgPool` | 0 | 0 |
| `get_by_id`, pooled connection | 22.04 | 3505 |
| `Arc<dyn Trait>` over `Database`, `by_id` | 23.04 | 4673 |
| `Arc<dyn Trait>` over `Database`, `email == $e && nick == $n` | 30.04 | 5068 |

What they say:

- **The caller pays 4 allocations to build a lookup by id.** That is one
  more than the 1.99 baseline. The projection `Vec`, the key's owned values
  (a `Vec<Value>`) and the filter's nodes are each allocated per
  query. Two text parameters cost 9, because each `&str` becomes an owned
  `Value::Text`.
- **A `&str` key spares the caller's `String`** (upwell-rs/rupa#85):
  building a lookup of a `String` id costs 5 with `get::<Handle>("..")`,
  where a caller that had to pass `&String` paid 6. The 5 are the int-id
  lookup's 4 plus the key's one copy into `Value::Text`. A repository
  method built once (upwell-rs/rupa#36) binds the `&str` as it is, so
  `by_name(&str)` allocates 6 times, fewer than `by_id` (8), whose `Member`
  row is wider and decodes two `String`s.
- **A composite key costs its parts, not a copy of the key**
  (upwell-rs/rupa#82): `get::<Seat>(&(2, "handle42"))` builds with 9, the
  text key's 5 plus 4 boxed filter nodes: the second comparison's two
  operands and the `AND` joining the two (`team = $1 AND handle = $2`).
  The `(i64, &str)` key borrows; only the text part is copied into its
  `Value::Text`, as for a single key.
- **Rendering got cheaper than the baseline (8 → 5),** and a render-cache
  hit costs 1 allocation for `get_by_id` (the `params` vector it returns) and
  3 for two text parameters (the vector and the two cloned strings).
- **A SQLite lookup through the executor allocates 13 times; through a
  repository, 8** (the baseline: 12). A repository builds its statement
  once (#36), so a call pays for no IR, no render-cache lookup and no copy
  of its values. An `Arc<dyn Trait>` repository adds one (the boxed
  future), and type erasure through `Database` adds one more. A checkout
  through `Database` costs 2 where `SqlitePool` costs 0.
- **Boxing the future costs exactly one allocation.** The memory backend
  shows it as 14 against 15, as the baseline showed 12 against 13: a
  concrete repository's inherent methods return unboxed futures, and a call
  through `Arc<dyn Trait>` boxes one `RepoFuture` (upwell-rs/rupa#33 kept
  both counts). The
  memory backend allocates about once per row it scans (114 over 100 rows),
  so measure it on small tables.
- **Postgres adds about 9 allocations per lookup over SQLite.** The extra
  0.04 per call is amortized: about one allocation every 25 calls, likely
  the connection's buffers growing. So those counts are means, and that is
  another reason they aren't pinned.

## `Executor::run` (#166)

2026-12-04, Linux, Rust 1.100, release profile, the same machine before and
after. upwell-rs/rupa#166 replaced the `Completion` dispatch behind
`query.execute(&handle)` with `Executor::run` on the mode traits. A concrete
async executor now returns its own future, so the static async path no
longer boxes one per call. Two cases were added first, to measure that path
on an executor rather than through a repository:

| case | allocations before | after | bytes before | after |
|---|---|---|---|---|
| `sqlite/blocking_executor_by_id`: `get(..).execute(&Blocking(SqliteExecutor))` | 14 | 13 | 2572 | 1052 |
| `memory/async_executor_by_id`: `get(..).execute(&AsyncMemoryDb)` | 16 | 15 | 2560 | 976 |
| `sqlite/dyn_repo_by_id`: `Arc<dyn Trait>` over the pool | 14 | 14 | 3260 | 1820 |

Every other count and byte total is unchanged.

- **The async executor path costs what the sync one does.** `Blocking`
  over `SqliteExecutor` now allocates exactly as `SqliteExecutor` itself
  (13, 1052 B), and the memory backend's executor exactly as its concrete
  repository (15, 976 B). The one allocation removed is the boxed future.
- **A boxed repository future got smaller.** A sync connection behind an
  `Arc<dyn Trait>` repository completes into `std::future::ready(..)` now,
  not into an async state machine that held the query. `RepoFuture` still
  boxes it (1 allocation), but the box is 1440 B smaller.

Criterion, `execute` bench, `sqlite/get_by_id`, compared with
`--baseline` against a run on the base. The machine was loaded (load average
5–7, another build running), so changes of 2–3% are within its noise:

| benchmark | before | after |
|---|---|---|
| `executor` | 1.96 µs | 1.99–2.01 µs |
| `executor_render_uncached` | 2.12 µs | 2.13–2.17 µs |
| `blocking_executor` | 2.07 µs | 2.02–2.03 µs (−2.2%) |
| `repo_shared` | 2.07 µs | 2.05 µs (−0.6 to −0.8%) |
| `repo_database` | 2.47 µs | 2.43–2.50 µs |

`repo_shared` runs the same sync `Executor::run` as `executor` and didn't
slow down, so the `executor` row reads as noise rather than a cost of the
new path.

## Statements built once (#36)

2026-12-04, Linux, Rust 1.100, release profile, the same machine and
session, the base (`000fa98b`) against the change. upwell-rs/rupa#36 builds
a repository method's statement once, renders it once per dialect, and
binds each call's arguments as borrowed `ValueRef`s; rusqlite and Postgres
bind them without copying. Allocations per call:

| case | allocations before | after | bytes before | after |
|---|---|---|---|---|
| `sqlite/repo_by_id`: sync repository over the pool | 13 | 8 | 1052 | 412 |
| `sqlite/repo_by_str_id`: `by_name(&str)` | 13 | 6 | 928 | 368 |
| `sqlite/repo_email_and_nick`: two `&str` params | 20 | 8 | 1471 | 428 |
| `sqlite/dyn_repo_by_id`: `Arc<dyn Trait>` over the pool | 14 | 9 | 1820 | 748 |
| `sqlite/dyn_repo_database_by_id`: `Arc<dyn Trait>` over `Database` | 15 | 10 | 3340 | 892 |
| `sqlite/dyn_repo_database_email_and_nick` | 22 | 10 | 3759 | 860 |
| `memory/static_repo_by_id` | 15 | 14 | 976 | 944 |
| `memory/dyn_repo_by_id` | 16 | 15 | 3248 | 2576 |
| `memory/dyn_repo_by_id/100_rows` | 115 | 114 | 6420 | 5748 |

Every other count and byte total is unchanged: the executor cases run a
`Query` built per call, as before.

- **A lookup by id drops from 13 allocations to 8, two text params from
  20 to 8.** What is left is the driver's: SQLite's row, the decoded
  `String`s and the result. Two text params now cost what one int does,
  since neither is copied.
- **Erasure no longer copies the values.** `Database` forwards
  `execute_bound` to the driver, so `Arc<dyn Trait>` over `Database`
  costs one more than over the pool (the erased checkout), as before.
- **The memory backend saves one.** It runs the default `execute_bound`,
  which copies the statement with the call's values in place, as do MySQL
  and sqlx.

Criterion, `execute` bench, each tree saved as its own baseline
(`--save-baseline before` / `after`), run one after the other on an idle
machine. `sqlite_repository` is new: the allocation cases' sync repository
over the pool, timed.

| benchmark | before | after | change |
|---|---|---|---|
| `sqlite_repository/by_id` | 1.64 µs | 1.11 µs | −33% |
| `sqlite_repository/email_and_nick` | 2.09 µs | 1.38 µs | −34% |
| `sqlite/get_by_id/repo_shared` (`Arc<dyn>` over the executor) | 2.00 µs | 1.56 µs | −22% |
| `sqlite/get_by_id/repo_database` (`Arc<dyn>` over `Database`) | 2.45 µs | 1.81 µs | −26% |
| `sqlite/get_by_id/executor` (unchanged path) | 1.98 µs | 2.06 µs | +4% |

The executor path's code is the same in both trees, so its +4% is the
run-to-run spread on this machine, and a bound on how far the other rows
can be trusted.


## Writes built once (#259)

2026-12-05, Linux, Rust 1.100, release profile, the same machine, the base
(`6e51d482`) against the change. upwell-rs/rupa#259 builds a repository
method's write of one value once, as #36 did for lookups: an insert, an
upsert, an update by id and a delete by entity, by id or by condition.
Write shapes lend their values (`ValueRef`), so a call binds them without
copying, from an inline buffer of up to sixteen. An update whose patch
leaves a column unchanged builds its own statement, as before; a write of
several rows too. Allocations per call:

| case | allocations before | after | bytes before | after |
|---|---|---|---|---|
| `sqlite/repo_insert`: `Note` with a generated id and a `String` | 8 | 1 | 658 | 72 |
| `sqlite/repo_update`: a whole `Member` row written back by id | 11 | 1 | 1028 | 80 |
| `sqlite/repo_patch`: `NickPatch { id, nick: Some(..) }` | 9 | 1 | 1068 | 64 |

The before figures are from the same cases run on the base, where the
three cases didn't exist yet (and `Member` derived `Updatable`). No
statement is built, rendered or looked up, and no value is copied: one
allocation per call is left, the same for all three.
