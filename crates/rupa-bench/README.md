# rupa-bench

## Role

Criterion benchmarks for rupa, and an allocations-per-call bench. Not
published. See `docs/benchmarks.md`.

## Usage

```sh
cargo bench -p rupa-bench --bench build_render --bench execute -- --quick
cargo bench -p rupa-bench --bench allocs    # allocations per call, deterministic
```

## Internal role

Shared fixtures (entities, generated rows) live in `src/lib.rs`; each bench
is a file under `benches/`. `src/allocs/` holds the counting global
allocator and the allocation cases. `benches/allocs.rs` prints them, and
`tests/allocs.rs` pins their counts.

## Feature flags

None.
