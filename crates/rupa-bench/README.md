# rupa-bench

## Role

Criterion benchmarks for rupa, and an allocations-per-call bench. Not
published. See `docs/benchmarks.md`.

## Usage

```sh
cargo bench -p rupa-bench --bench build_render --bench execute -- --quick
cargo bench -p rupa-bench --bench allocs    # allocations per call, deterministic
```

The `postgres` and `drivers` benches, and the Postgres cases of `allocs`, need
a database server. Start throwaway ones from the repository root:

```sh
podman-compose up -d      # or: docker compose up -d
cargo bench -p rupa-bench --bench postgres -- --quick
podman-compose down -v    # removes the servers and their data
```

A bench uses, in order: the URL in `RUPA_BENCH_POSTGRES_URL` /
`RUPA_BENCH_MYSQL_URL`; the compose server, when something answers on its
port (PostgreSQL 15432, MySQL 13306, loopback only); for `drivers`, its own
testcontainer. `allocs` and `postgres` skip, with a note on stderr, when
there is no server. A server that is still starting is waited for (up to 60
seconds); one that refuses for good, such as an unknown database or a wrong
password, stops the bench at once. The compose servers serve a database named
`rupa_bench`; one started from an older `compose.yaml` needs
`podman-compose down -v` and `up -d`. The `postgres` and `drivers` benches drop
and recreate a `users` table and `allocs` a `members` table, so never point a
variable at a database you use.

## Internal role

Shared fixtures (entities, generated rows) live in `src/lib.rs`, and
`src/servers.rs` decides which server a bench uses; each bench
is a file under `benches/`. `src/allocs/` holds the counting global
allocator and the allocation cases. `benches/allocs.rs` prints them, and
`tests/allocs.rs` pins their counts.

## Feature flags

None.
