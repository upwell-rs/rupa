# Performance principles

Status: **agreed goal** (2026-12-03). It applies to every change on a hot
path. Tracking: #201 (baseline), #36, #166, #174.

## The goal

On the **default path**, rupa does **the same work as hand-written driver
code for the same statement, and no more**. The default path is a concrete
repository or executor on a typed connection or pool, sync or async.

This is zero-cost as Rust uses the term: *what you don't use, you don't pay
for; and what you do use, you couldn't hand-code any better.* The reference
is real code, not a feeling. For a SQLite lookup it is `prepare_cached`, bind
the parameters, and decode straight from the row into the struct. #201 adds
these baselines to `rupa-bench`, next to the rupa cases they mirror.

We get **as close to that as we possibly can, without sacrificing either of
these**:

1. **API usability.** Users write the code the API invites: plain builders,
   `#[query]`, repository traits, readable errors, reasonable compile times.
   A speedup that forces type-level gymnastics on users, or makes error
   messages unreadable, isn't worth it. Optimise behind the API, in macros,
   statics and drivers, not by making users write worse code.
2. **Actual performance.** Time, throughput under concurrency, round trips
   and the plan the database picks. Low allocation counts don't settle any of
   these.

Correctness and the "same meaning on every backend" rule come before both
(see [`architecture.md`](../architecture.md)).

## Allocations are a proxy, not the goal

Allocation counts are pinned in CI because they're exact and cheap to check.
But a path can allocate nothing and still be slow. Every hot-path change
considers the algorithm too:

- **Per-call work grows only with the statement and its rows.** Never with
  things the caller can't see: the number of cached shapes, entities,
  repository methods or open connections. Lookups on the hot path are O(1)
  (an index, or a hash of the statement), never a scan.
- **Shared state on the hot path is built for contention.** The render cache
  is sharded, and the per-method statics from #36 need no lock at all. A new
  piece of shared state is benchmarked under concurrency (`concurrent_64`),
  not only single-threaded.
- **No hidden round trips.** rupa never adds a statement the caller didn't
  ask for. Where a feature needs a second one (the `COUNT` fallback for an
  empty `Paged<T>` page in #25), it's documented and measured against the
  one-statement alternative.
- **The emitted SQL is what an expert would write.** Predicates stay
  index-friendly: no `($1 IS NULL OR col = $1)` as a default for optional
  filters, and no function wrapped around an indexed column unless the user
  asked for it. Keyset pagination is offered next to `OFFSET`, which grows
  with the page number. Relations load in batches (`IN` or a join), never one
  query per parent row (#24).
- **Bounded variety.** Each distinct SQL text costs a render, a cache slot
  and a prepared statement on every connection. Features that multiply
  shapes say how many, and keep the number small: a presence bitmask for
  optional filters, and power-of-two `IN`-list lengths where the database
  can't take a whole list as one parameter.
- **Streams read in batches**, not one row per round trip, and stop reading
  when the caller stops.

A feature that generates new SQL shapes shows, in its PR, the plan
PostgreSQL picks for that SQL on a realistically sized table.

## How it's measured

| what | how | gate |
|---|---|---|
| allocations per call | `allocs` bench, counting allocator | pinned in CI |
| distance to hand-written code | baseline cases beside the rupa cases (#201) | typed SQLite path ≤ baseline allocations, once #36 and #166 land |
| time | Criterion (`build_render`, `execute`, `drivers`, `postgres`) | recorded in [`benchmarks.md`](../benchmarks.md) and compared by hand; too noisy to gate CI on |
| throughput under contention | `concurrent_64` | recorded |
| database-side cost | the plan for new SQL shapes, row counts read | shown in the PR |

## Where we stand

Measured against hand-written rusqlite, a repository `by_id` on SQLite
allocates 8 times (13 before #36); the hand-written code allocates about 2
(the two decoded `String`s). The gaps and what removes them:

| gap | removed by |
|---|---|
| the statement's IR is rebuilt on every call | removed by #36: one static statement per method |
| the rendered SQL is found through the shape cache | removed by #36: a per-dialect slot (array index); a bitmask table for #25 filters is still open |
| text parameters are copied into `Value::Text` | removed by #36 on rusqlite and Postgres: borrowed binding |
| every driver buffers rows into `Box<dyn RowCursor>` before decoding | a driver's own `Executor::run` (#166 added the seam; the overrides are additive) |
| one boxed future per async call | removed on the static path by #166 (`Executor::run`); #174 (`RepoFuture` on `Arc<dyn>`) |

On PostgreSQL and MySQL a round trip dominates all of these, so there the
prepared-statement cache matters most. It stays keyed by SQL text: a
statement built once renders its text once, so a lookup costs a hash of an
`Arc<str>` it already holds.

## Costs we accept, on purpose

- **Opt-in features cost what they say.** Type erasure (`dynamic`,
  `Database`), `Arc<dyn Trait>` repositories and the in-memory test backend
  are measured and documented, and not on the default path.
- **The first call of a statement renders it**, about 0.3–1 µs once per
  process and dialect. SQL built at compile time would remove only that.
- **Builder queries assembled at run time go through the render cache.**
  They have no compile-time identity. Repository methods whose statement
  doesn't depend on their values are built once instead (#36), and free
  `#[query]` functions return a query the caller owns.

## What we don't do: SQL built in the type system

Building SQL text in the type system (associated consts composed by generic
impls) works on stable Rust. We decided against it as the way to speed up
queries:

- Once #36 lands, the steady state is the same: no lookup per call. Building
  SQL at compile time saves only the first render.
- It needs a type per column, a second renderer in `const fn` that must
  always agree with `rupa-sql`, and a second form of every DSL function.
  Composing queries at run time would need a boxed fallback anyway.
- It costs exactly the usability this page protects: nested query types,
  slower compiles, unreadable errors.

Types pay off in rupa for correctness instead: source typing for
expressions (#94), capability markers and typed results.
