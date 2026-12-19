//! Runners of the streamed-result cases (`rows_*`) and of the run-time text
//! cases, on executors, pools and a single shared connection, in both modes.

use rupa::asynchronous::Transactional;

use crate::{Harness, SyncHarness, rows};

/// Runs the streamed-result cases (`rows_*`) on an async executor.
pub async fn run_rows<H: Harness>(h: &mut H)
where
    H::Exec: rupa::asynchronous::Portal + Transactional,
    for<'e> <H::Exec as Transactional>::Tx<'e>: rupa::asynchronous::Portal,
{
    macro_rules! cases {
        ($($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            rows::asynchronous::$case(h.exec()).await;
        )*};
    }
    cases!(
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

    macro_rules! loaded {
        ($($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            rows::loaded::asynchronous::$case(h.exec()).await;
        )*};
    }
    loaded!(
        rows_load_every_level,
        rows_load_dropped_early_free_the_executor,
        rows_load_in_a_transaction,
        rows_load_through_a_repository,
    );

    macro_rules! opened {
        ($($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            rows::opened::$case(h.exec()).await;
        )*};
    }
    opened!(rows_opened_by_awaiting, rows_opened_fail_to_open_when_busy);
}

/// Runs the streamed-result cases (`rows_*`) on a sync executor.
pub fn run_rows_sync<H: SyncHarness>(h: &mut H)
where
    for<'e> <H::Exec as rupa::sync::Transactional>::Tx<'e>: rupa::sync::Portal,
{
    macro_rules! cases {
        ($($case:ident),* $(,)?) => {$(
            h.reset();
            eprintln!("conformance {}", stringify!($case));
            rows::sync::$case(h.exec());
        )*};
    }
    cases!(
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

    macro_rules! loaded {
        ($($case:ident),* $(,)?) => {$(
            h.reset();
            eprintln!("conformance {}", stringify!($case));
            rows::loaded::sync::$case(h.exec());
        )*};
    }
    loaded!(
        rows_load_every_level,
        rows_load_dropped_early_free_the_executor,
        rows_load_in_a_transaction,
        rows_load_through_a_repository,
    );

    macro_rules! opened {
        ($($case:ident),* $(,)?) => {$(
            h.reset();
            eprintln!("conformance {}", stringify!($case));
            rows::opened::sync::$case(h.exec());
        )*};
    }
    opened!(rows_opened_when_called, rows_opened_fail_to_open_when_busy);
}

/// Runs the run-time text cases ([`rows::run_time_text`]) on an async SQL
/// executor. The memory backend refuses raw SQL, so it does not run them.
pub async fn run_run_time_text<H: Harness>(h: &mut H)
where
    H::Exec: rupa::asynchronous::Portal + Transactional,
    for<'e> <H::Exec as Transactional>::Tx<'e>: rupa::asynchronous::Portal,
{
    macro_rules! cases {
        ($($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            rows::run_time_text::asynchronous::$case(h.exec()).await;
        )*};
    }
    cases!(
        rows_of_run_time_text,
        rows_of_run_time_text_in_a_transaction,
    );
}

/// [`run_run_time_text`] on a sync SQL executor.
pub fn run_run_time_text_sync<H: SyncHarness>(h: &mut H)
where
    for<'e> <H::Exec as rupa::sync::Transactional>::Tx<'e>: rupa::sync::Portal,
{
    macro_rules! cases {
        ($($case:ident),* $(,)?) => {$(
            h.reset();
            eprintln!("conformance {}", stringify!($case));
            rows::run_time_text::sync::$case(h.exec());
        )*};
    }
    cases!(
        rows_of_run_time_text,
        rows_of_run_time_text_in_a_transaction,
    );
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
