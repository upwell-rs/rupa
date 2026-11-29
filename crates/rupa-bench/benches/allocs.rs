//! Heap allocations per call, counted by a global allocator that only this
//! binary installs, so the timing benches run on the plain system allocator.
//!
//! ```text
//! cargo bench -p rupa-bench --bench allocs              # every case without a server
//! cargo bench -p rupa-bench --bench allocs -- sqlite    # cases whose name contains "sqlite"
//! RUPA_BENCH_POSTGRES_URL=postgres://postgres:postgres@localhost/postgres \
//!     cargo bench -p rupa-bench --bench allocs -- postgres
//! ```
//!
//! Prints a Markdown table: allocations and bytes requested per call over
//! `CALLS` warm calls. The counts are deterministic, so two runs print the
//! same table; `tests/allocs.rs` pins the key ones.

use rupa_bench::allocs::{self, Case, CountingAlloc};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Unmeasured calls first: they fill the render and statement caches.
const WARMUP: usize = 100;
/// Measured calls per case.
const CALLS: usize = 10_000;

fn main() {
    assert!(
        allocs::installed(),
        "the counting allocator is not installed"
    );

    let filter = std::env::args().skip(1).find(|arg| !arg.starts_with('-'));
    let mut cases = allocs::local();

    match std::env::var("RUPA_BENCH_POSTGRES_URL") {
        Ok(url) => cases.extend(allocs::postgres(&url)),
        Err(_) => eprintln!("RUPA_BENCH_POSTGRES_URL is not set; skipping the Postgres cases"),
    }

    println!("| case | allocations/call | bytes/call | 1.99 baseline |");
    println!("|---|---|---|---|");

    for case in cases
        .iter_mut()
        .filter(|case| filter.as_deref().is_none_or(|f| case.name.contains(f)))
    {
        print_row(case);
    }
}

fn print_row(case: &mut Case) {
    let measured = case.measure(WARMUP, CALLS);
    let allocations = match measured.allocations_per_call() {
        Some(exact) => exact.to_string(),
        None => format!("{:.2}", measured.mean_allocations()),
    };
    let baseline = case
        .baseline
        .map_or_else(|| "-".to_owned(), |b| b.to_string());

    println!(
        "| `{}` | {allocations} | {:.0} | {baseline} |",
        case.name,
        measured.mean_bytes()
    );
}
