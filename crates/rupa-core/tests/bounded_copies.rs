//! Bounded constructors check borrowed input before they copy it: a refused
//! value is never allocated. Its own test binary, because it installs a
//! counting global allocator.

use std::alloc::{GlobalAlloc, Layout, System};
use std::cell::Cell;

use rupa_core::{BytesTooLong, TooLong, VarBinary, VarChar};

/// The system allocator, counting the allocations of each thread.
struct Counting;

thread_local! {
    static ALLOCATIONS: Cell<usize> = const { Cell::new(0) };
}

// SAFETY: every call is forwarded unchanged to `System`; the thread-local
// counter has a const initializer and no destructor, so touching it never
// allocates or recurses into the allocator.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        let _ = ALLOCATIONS.try_with(|count| count.set(count.get() + 1));

        // SAFETY: the caller upholds `GlobalAlloc::alloc`'s contract.
        unsafe { System.alloc(layout) }
    }

    unsafe fn dealloc(&self, ptr: *mut u8, layout: Layout) {
        // SAFETY: `ptr` was allocated by `System` through `alloc` above.
        unsafe { System.dealloc(ptr, layout) }
    }
}

#[global_allocator]
static ALLOCATOR: Counting = Counting;

/// The value `run` returns and how many allocations it made on this thread.
fn allocations<T>(run: impl FnOnce() -> T) -> (T, usize) {
    let before = ALLOCATIONS.with(Cell::get);
    let value = run();
    let after = ALLOCATIONS.with(Cell::get);

    (value, after - before)
}

#[test]
fn oversized_borrowed_bytes_are_refused_without_a_copy() {
    let bytes = [7_u8; 64];

    let (refused, count) = allocations(|| VarBinary::<4>::new(bytes.as_slice()));

    assert_eq!(refused, Err(BytesTooLong { max: 4, len: 64 }));
    assert_eq!(count, 0, "a refused slice is never copied");
}

#[test]
fn fitting_borrowed_bytes_are_copied_once_and_owned_bytes_never() {
    let bytes = vec![1_u8, 2, 3];

    let (borrowed, borrowed_count) = allocations(|| VarBinary::<4>::new(bytes.as_slice()));
    let (owned, owned_count) = allocations(|| VarBinary::<4>::new(bytes));

    assert_eq!(borrowed.as_deref(), Ok([1, 2, 3].as_slice()));
    assert_eq!(owned.as_deref(), Ok([1, 2, 3].as_slice()));
    assert_eq!(borrowed_count, 1, "a fitting slice is copied once");
    assert_eq!(owned_count, 0, "owned bytes are kept without a copy");
}

#[test]
fn oversized_borrowed_text_is_refused_without_a_copy() {
    let text = "a".repeat(64);

    let (refused, count) = allocations(|| VarChar::<4>::new(text.as_str()));

    assert_eq!(refused, Err(TooLong { max: 4, len: 64 }));
    assert_eq!(count, 0, "refused text is never copied");
}

#[test]
fn fitting_borrowed_text_is_copied_once_and_owned_text_never() {
    let text = String::from("ada");

    let (borrowed, borrowed_count) = allocations(|| VarChar::<4>::new(text.as_str()));
    let (owned, owned_count) = allocations(|| VarChar::<4>::new(text));

    assert_eq!(borrowed.as_deref(), Ok("ada"));
    assert_eq!(owned.as_deref(), Ok("ada"));
    assert_eq!(borrowed_count, 1, "fitting text is copied once");
    assert_eq!(owned_count, 0, "owned text is kept without a copy");
}
