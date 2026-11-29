//! The counting allocator and the per-call measurement built on it.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;
use std::hint::black_box;

/// A global allocator that forwards to [`System`] and counts, on the thread
/// that is measuring, every allocation and the bytes it asked for.
///
/// It only counts inside [`count`], and only on the calling thread, so
/// allocations by other threads (a pool's reaper, the test harness) never
/// make a count vary between runs. `realloc` counts as an allocation, with
/// its new size: it is a call into the allocator that may move the block.
///
/// Install it in the binary that measures:
///
/// ```
/// use rupa_bench::allocs::{self, CountingAlloc};
///
/// #[global_allocator]
/// static ALLOC: CountingAlloc = CountingAlloc;
///
/// fn main() {
///     assert!(allocs::installed());
/// }
/// ```
pub struct CountingAlloc;

/// Allocations made and bytes requested.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Counts {
    /// Calls to `alloc`, `alloc_zeroed` and `realloc`.
    pub allocations: u64,
    /// Bytes those calls requested.
    pub bytes: u64,
}

thread_local! {
    /// The running tally while this thread measures; `None` otherwise.
    static TALLY: Cell<Option<Counts>> = const { Cell::new(None) };
}

fn record(size: usize) {
    // Ignored error: the slot is gone only during thread teardown, when
    // nothing is being measured.
    let _ = TALLY.try_with(|tally| {
        if let Some(counts) = tally.get() {
            tally.set(Some(Counts {
                allocations: counts.allocations + 1,
                bytes: counts.bytes + size as u64,
            }));
        }
    });
}

// SAFETY: every method forwards to `System` with its arguments unchanged.
// Counting touches only a const-initialized thread-local `Cell` without a
// destructor, which never allocates or re-enters the allocator.
unsafe impl GlobalAlloc for CountingAlloc {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        record(layout.size());

        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract, which `System` shares.
        unsafe { System.alloc(layout) }
    }

    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        record(layout.size());

        // SAFETY: as for `alloc`.
        unsafe { System.alloc_zeroed(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` came from `System` through this allocator, with `layout`.
        unsafe { System.dealloc(ptr, layout) }
    }

    unsafe fn realloc(&self, ptr: *mut u8, layout: Layout, new_size: usize) -> *mut u8 {
        record(new_size);

        // SAFETY: `ptr` came from `System` through this allocator, with `layout`;
        // the caller upholds `realloc`'s contract for `new_size`.
        unsafe { System.realloc(ptr, layout, new_size) }
    }
}

/// Runs `f`, counting what it allocates on this thread.
pub fn count<R>(f: impl FnOnce() -> R) -> (R, Counts) {
    TALLY.set(Some(Counts::default()));

    let out = f();
    let counts = TALLY.replace(None).unwrap_or_default();

    (out, counts)
}

/// Whether [`CountingAlloc`] is this binary's global allocator: without it
/// every count is zero, which would pass any pin.
pub fn installed() -> bool {
    let (boxed, counts) = count(|| black_box(Box::new(0u64)));

    drop(boxed);

    counts.allocations == 1
}

/// The allocations of `calls` warm calls, after `warmup` unmeasured ones
/// (which fill caches: rendered SQL, prepared statements, thread-local
/// buffers).
pub fn measure(warmup: usize, calls: usize, mut call: impl FnMut()) -> Measured {
    for _ in 0..warmup {
        call();
    }

    let ((), counts) = count(|| {
        for _ in 0..calls {
            call();
        }
    });

    Measured { calls, counts }
}

/// What [`measure`] counted.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Measured {
    /// The measured calls.
    pub calls: usize,
    /// Their allocations, in total.
    pub counts: Counts,
}

impl Measured {
    /// Allocations per call, if every call allocated the same number. `None`
    /// means some allocation is amortized over calls (a buffer growing), which
    /// a per-call figure would hide.
    pub fn allocations_per_call(&self) -> Option<u64> {
        let calls = self.calls as u64;

        (calls > 0 && self.counts.allocations.is_multiple_of(calls))
            .then(|| self.counts.allocations / calls)
    }

    /// Mean allocations per call.
    pub fn mean_allocations(&self) -> f64 {
        self.counts.allocations as f64 / self.calls.max(1) as f64
    }

    /// Mean bytes requested per call.
    pub fn mean_bytes(&self) -> f64 {
        self.counts.bytes as f64 / self.calls.max(1) as f64
    }
}
