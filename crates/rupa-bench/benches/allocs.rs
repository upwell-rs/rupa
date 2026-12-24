//! Heap allocations per call, counted by a global allocator that only this
//! binary installs, so the timing benches run on the plain system allocator.
//!
//! ```text
//! cargo bench -p rupa-bench --bench allocs              # every case without a server
//! cargo bench -p rupa-bench --bench allocs -- sqlite    # cases whose name contains "sqlite"
//! podman-compose up -d                                  # then the Postgres cases run too
//! ```
//!
//! The Postgres cases use the server `compose.yaml` starts (port 15432), or
//! the one `RUPA_BENCH_POSTGRES_URL` names, whose `members` table they drop and
//! recreate. They run last, and the server is only looked for when the filter
//! selects one of them. With neither, they are skipped with a note on stderr; a
//! server that refuses ends the run with a failure code after the other rows.
//! stdout is only the table.
//!
//! Prints a Markdown table: allocations and bytes requested per call over
//! `CALLS` warm calls. The counts are deterministic, so two runs print the
//! same table; `tests/allocs.rs` pins the key ones.

use rupa_bench::allocs::{self, Case, CountingAlloc};
use rupa_bench::servers::{Server, exit_with};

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
    let selected = |name: &str| filter.as_deref().is_none_or(|f| name.contains(f));

    println!("| case | allocations/call | bytes/call | 1.99 baseline |");
    println!("|---|---|---|---|");
    print_rows(allocs::local(), selected);

    if !allocs::POSTGRES_CASES.into_iter().any(selected) {
        return;
    }

    match Server::Postgres.ready_url_or_skip("the Postgres cases") {
        Ok(Some(url)) => print_rows(allocs::postgres(&url), selected),
        Ok(None) => {}
        Err(e) => exit_with(&e),
    }
}

fn print_rows(mut cases: Vec<Case>, selected: impl Fn(&str) -> bool) {
    for case in cases.iter_mut().filter(|case| selected(case.name)) {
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
