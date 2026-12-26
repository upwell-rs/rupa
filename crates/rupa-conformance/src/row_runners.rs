//! Runners of the streamed-result cases (`rows_*`) and of the run-time text
//! cases, on executors, pools and a single shared connection, in both modes.

use rupa::asynchronous::Transactional;

use crate::{Harness, SyncHarness, rows};

/// Runs one case of the module `[$($module)::+]` on a freshly reset
/// harness, printing its name first. `$await` is `[.await]` for the async
/// mode and `[]` for the sync one.
macro_rules! run_one {
    ($h:ident, [$($await:tt)*], [$($module:ident)::+], $case:ident) => {
        $h.reset()$($await)*;
        eprintln!("conformance {}", stringify!($case));
        $($module)::+::$case($h.exec())$($await)*;
    };
}

/// Runs each of the cases with [`run_one!`].
macro_rules! run_each {
    ($h:ident, $await:tt, $module:tt, $($case:ident),* $(,)?) => {$(
        run_one!($h, $await, $module, $case);
    )*};
}

/// The streamed-result cases (`rows_*`) of `rows::$mode`, in run order.
macro_rules! rows_cases {
    ($h:ident, [$($await:tt)*], $mode:ident) => {
        run_each!(
            $h,
            [$($await)*],
            [rows::$mode],
            rows_read_every_row_in_order,
            rows_in_batches,
            rows_of_an_empty_result,
            rows_make_the_executor_busy,
            rows_dropped_early_free_the_executor,
            rows_in_a_transaction,
            rows_in_batches_in_a_transaction,
            rows_through_a_repository,
            rows_make_the_repository_busy,
            rows_through_a_borrowed_transaction,
        );
        run_each!(
            $h,
            [$($await)*],
            [rows::loaded::$mode],
            rows_load_every_level,
            rows_load_dropped_early_free_the_executor,
            rows_load_in_a_transaction,
            rows_load_through_a_repository,
        );
        run_each!(
            $h,
            [$($await)*],
            [rows::beside::$mode],
            rows_around_a_statement_beside_them,
        );
    };
}

/// The run-time text cases of `rows::run_time_text::$mode`, in run order.
macro_rules! run_time_text_cases {
    ($h:ident, [$($await:tt)*], $mode:ident) => {
        run_each!(
            $h,
            [$($await)*],
            [rows::run_time_text::$mode],
            rows_of_run_time_text,
            rows_of_run_time_text_in_a_transaction,
        );
    };
}

/// Runs the streamed-result cases (`rows_*`) on an async executor.
pub async fn run_rows<H: Harness>(h: &mut H)
where
    H::Exec: rupa::asynchronous::Portal + Transactional,
    for<'e> <H::Exec as Transactional>::Tx<'e>: rupa::asynchronous::Portal,
{
    rows_cases!(h, [.await], asynchronous);
    run_each!(
        h,
        [.await],
        [rows::opened],
        rows_opened_by_awaiting,
        rows_opened_fail_to_open_when_busy,
    );
}

/// Runs the streamed-result cases (`rows_*`) on a sync executor.
pub fn run_rows_sync<H: SyncHarness>(h: &mut H)
where
    for<'e> <H::Exec as rupa::sync::Transactional>::Tx<'e>: rupa::sync::Portal,
{
    rows_cases!(h, [], sync);
    run_each!(
        h,
        [],
        [rows::opened::sync],
        rows_opened_when_called,
        rows_opened_fail_to_open_when_busy,
    );
}

/// Runs the run-time text cases ([`rows::run_time_text`]) on an async SQL
/// executor. The memory backend refuses raw SQL, so it does not run them.
pub async fn run_run_time_text<H: Harness>(h: &mut H)
where
    H::Exec: rupa::asynchronous::Portal + Transactional,
    for<'e> <H::Exec as Transactional>::Tx<'e>: rupa::asynchronous::Portal,
{
    run_time_text_cases!(h, [.await], asynchronous);
}

/// [`run_run_time_text`] on a sync SQL executor.
pub fn run_run_time_text_sync<H: SyncHarness>(h: &mut H)
where
    for<'e> <H::Exec as rupa::sync::Transactional>::Tx<'e>: rupa::sync::Portal,
{
    run_time_text_cases!(h, [], sync);
}

/// Runs the streamed-result cases that need no transaction on async pools.
/// `pool(size)` opens a pool of at most `size` connections over an empty
/// conformance schema. Rows and both batch shapes read on a pool of two; a
/// result dropped early on a pool of one must return its connection, or
/// the next statement waits for a checkout until it times out; a
/// repository's streamed methods read on a pool of two, and its awaited
/// ones on a pool of one, whose every open checks the connection out.
pub async fn run_pool_rows<P>(mut pool: impl AsyncFnMut(u32) -> P)
where
    P: rupa::asynchronous::Portal + rupa::asynchronous::Transactional,
    for<'e> P::Tx<'e>: rupa::asynchronous::Portal,
{
    macro_rules! cases {
        ($($size:literal: $case:ident),* $(,)?) => {$(
            eprintln!("conformance {} on a pool of {}", stringify!($case), $size);
            rows::asynchronous::$case(&pool($size).await).await;
        )*};
    }
    cases!(
        2: rows_read_every_row_in_order,
        2: rows_in_batches,
        2: rows_of_an_empty_result,
        1: rows_dropped_early_free_the_executor,
        2: rows_side_by_side_on_a_pool,
        2: rows_through_a_repository,
    );

    macro_rules! loaded {
        ($($size:literal: $case:ident),* $(,)?) => {$(
            eprintln!("conformance {} on a pool of {}", stringify!($case), $size);
            rows::loaded::asynchronous::$case(&pool($size).await).await;
        )*};
    }
    loaded!(
        2: rows_load_every_level,
        1: rows_load_dropped_early_free_the_executor,
        2: rows_load_through_a_repository,
    );

    eprintln!("conformance rows_opened_by_awaiting on a pool of 1");
    rows::opened::rows_opened_by_awaiting(&pool(1).await).await;
}

/// [`run_pool_rows`] on sync pools, with a repository's iterators opened
/// when called on a pool of one.
pub fn run_pool_rows_sync<P>(mut pool: impl FnMut(u32) -> P)
where
    P: rupa::sync::Portal + rupa::sync::Transactional,
    for<'e> P::Tx<'e>: rupa::sync::Portal,
{
    macro_rules! cases {
        ($($size:literal: $case:ident),* $(,)?) => {$(
            eprintln!("conformance {} on a pool of {}", stringify!($case), $size);
            rows::sync::$case(&pool($size));
        )*};
    }
    cases!(
        2: rows_read_every_row_in_order,
        2: rows_in_batches,
        2: rows_of_an_empty_result,
        1: rows_dropped_early_free_the_executor,
        2: rows_side_by_side_on_a_pool,
        2: rows_through_a_repository,
    );

    macro_rules! loaded {
        ($($size:literal: $case:ident),* $(,)?) => {$(
            eprintln!("conformance {} on a pool of {}", stringify!($case), $size);
            rows::loaded::sync::$case(&pool($size));
        )*};
    }
    loaded!(
        2: rows_load_every_level,
        1: rows_load_dropped_early_free_the_executor,
        2: rows_load_through_a_repository,
    );

    eprintln!("conformance rows_opened_when_called on a pool of 1");
    rows::opened::sync::rows_opened_when_called(&pool(1));
}

/// Runs the streamed-result cases on one connection shared as a pool of
/// one, `Database::single`: `single()` opens one over an empty conformance
/// schema. A stream holds the connection until it's dropped, and other
/// statements wait for it, so the cases that expect `Busy` or two streams
/// side by side don't apply; transactions, repositories through `&dyn`
/// and [`rows_hold_a_single_connection`](rows::single) do, as do
/// repository streams opened by awaiting them ([`rows::opened`]).
pub async fn run_single_rows(mut single: impl AsyncFnMut() -> rupa::Database) {
    macro_rules! cases {
        ($($($path:ident)::+),* $(,)?) => {$(
            eprintln!("conformance {} on a single connection", stringify!($($path)::+));
            rows::$($path)::+(&single().await).await;
        )*};
    }
    cases!(
        asynchronous::rows_read_every_row_in_order,
        asynchronous::rows_in_batches,
        asynchronous::rows_of_an_empty_result,
        asynchronous::rows_dropped_early_free_the_executor,
        asynchronous::rows_in_a_transaction,
        asynchronous::rows_in_batches_in_a_transaction,
        asynchronous::rows_through_a_repository,
        asynchronous::rows_through_a_borrowed_transaction,
        loaded::asynchronous::rows_load_every_level,
        loaded::asynchronous::rows_load_dropped_early_free_the_executor,
        loaded::asynchronous::rows_load_in_a_transaction,
        loaded::asynchronous::rows_load_through_a_repository,
        single::rows_hold_a_single_connection,
        opened::rows_opened_by_awaiting,
    );
}
