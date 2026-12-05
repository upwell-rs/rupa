//! Pins the allocations per call of the `allocs` bench cases that need no
//! server, so a change that adds (or removes) an allocation on a hot path
//! fails here and is seen in review.
//!
//! The pins are exact: the counts are deterministic (same cases, same
//! order, counted on the measuring thread only), so any difference is a
//! real change. A drop is a win to record, not noise to tolerate; pinning
//! only an upper bound would let the documented numbers go stale. Every
//! case must also allocate the same amount on every call, so nothing
//! amortized (a buffer growing now and then) hides in a per-call figure.

use rupa_bench::allocs::{self, CountingAlloc};

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Unmeasured calls first: they fill the render and statement caches.
const WARMUP: usize = 100;
/// Measured calls per case: enough to show that each call allocates alike.
const CALLS: usize = 1_000;

/// Allocations per warm call, per case. Keep in step with the table in
/// `docs/benchmarks.md` ("Allocations per call").
const PINS: &[(&str, u64)] = &[
    ("build/get_by_id", 4),
    ("build/get_by_str_id", 5),
    ("build/get_by_string_id", 6),
    ("build/get_by_composite_id", 9),
    ("build/email_and_nick", 9),
    ("render/uncached/get_by_id", 5),
    ("render/uncached/email_and_nick", 8),
    ("render/cached/get_by_id", 1),
    ("render/cached/email_and_nick", 3),
    ("decode/member", 2),
    ("pool/checkout_return", 0),
    ("pool/database_checkout_return", 2),
    ("pool/database_begin_rollback", 6),
    ("sqlite/executor_by_id", 13),
    ("sqlite/executor_by_composite_id", 17),
    ("sqlite/blocking_executor_by_id", 13),
    ("sqlite/repo_by_id", 8),
    ("sqlite/repo_by_str_id", 6),
    ("sqlite/repo_email_and_nick", 8),
    ("sqlite/repo_insert", 1),
    ("sqlite/repo_update", 1),
    ("sqlite/repo_patch", 1),
    ("sqlite/dyn_repo_by_id", 9),
    ("sqlite/dyn_repo_database_by_id", 10),
    ("sqlite/dyn_repo_database_email_and_nick", 10),
    ("memory/async_executor_by_id", 15),
    ("memory/static_repo_by_id", 14),
    ("memory/dyn_repo_by_id", 15),
    ("memory/dyn_repo_by_id/100_rows", 114),
];

#[test]
fn counting_allocator_is_installed() {
    assert!(
        allocs::installed(),
        "CountingAlloc is not the global allocator"
    );
}

#[test]
fn allocations_per_call_match_the_pins() {
    let mut cases = allocs::local();
    let mut mismatches = Vec::new();

    assert!(
        allocs::installed(),
        "CountingAlloc is not the global allocator"
    );
    assert_eq!(
        cases.iter().map(|case| case.name).collect::<Vec<_>>(),
        PINS.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        "every case needs a pin, in the same order",
    );

    for (case, (_, pinned)) in cases.iter_mut().zip(PINS) {
        let measured = case.measure(WARMUP, CALLS);

        match measured.allocations_per_call() {
            Some(per_call) if per_call == *pinned => {}
            Some(per_call) => mismatches.push(format!(
                "  {}: pinned {pinned}, measured {per_call}",
                case.name
            )),
            None => mismatches.push(format!(
                "  {}: pinned {pinned}, measured {:.2} on average (not the same on every call)",
                case.name,
                measured.mean_allocations()
            )),
        }
    }

    assert!(
        mismatches.is_empty(),
        "allocations per call changed:\n{}\n\n\
         If the change is intended, update PINS in crates/rupa-bench/tests/allocs.rs and the \
         \"Allocations per call\" table in docs/benchmarks.md; \
         `cargo bench -p rupa-bench --bench allocs` prints the new table.",
        mismatches.join("\n"),
    );
}
