//! Runs the observation cases in order.

use super::{locks, statements, streams};

/// Runs the observation cases on one mode's executor, over an empty
/// conformance schema, and `slow_statement` on `slow`.
macro_rules! run_cases {
    ($mode:ident, $e:ident, $slow:ident, [$($await:tt)*]) => {{
        macro_rules! run {
            ($on:ident: $module:ident::$case:ident) => {
                eprintln!("conformance observed {}", stringify!($case));
                $module::$mode::$case($on)$($await)*;
            };
        }

        run!($e: statements::plain_statements);
        run!($e: statements::a_bound_statement);
        run!($e: statements::run_time_text);
        run!($e: streams::a_streamed_query);
        run!($e: streams::a_statement_beside_a_cursor);
        run!($e: streams::statements_in_a_transaction);
        run!($e: streams::rows_in_a_transaction);
        run!($e: streams::batches_in_a_transaction);
        run!($e: streams::a_stream_through_an_erased_transaction);
        run!($e: streams::a_stream_that_opens_a_snapshot);
        run!($e: streams::a_stream_that_fails_while_it_runs);
        run!($e: locks::an_application_lock);
        run!($e: locks::an_owed_lock_release);
        run!($e: statements::a_unique_violation);
        run!($slow: statements::a_slow_statement);
    }};
}

/// Runs the observation cases on an async SQL executor whose conformance
/// schema is empty. `slow` is an executor of the same database with a
/// threshold every statement reaches (`with_slow_statement`).
pub async fn run_observed<E>(e: &E, slow: &E)
where
    E: rupa::asynchronous::Portal
        + rupa::asynchronous::Transactional
        + rupa::asynchronous::TxConnection,
    for<'e> <E as rupa::asynchronous::Transactional>::Tx<'e>: rupa::asynchronous::Portal,
{
    run_cases!(asynchronous, e, slow, [.await]);
}

/// [`run_observed`] on a sync SQL executor.
pub fn run_observed_sync<E>(e: &E, slow: &E)
where
    E: rupa::sync::Portal + rupa::sync::Transactional + rupa::sync::TxConnection,
    for<'e> <E as rupa::sync::Transactional>::Tx<'e>: rupa::sync::Portal,
{
    run_cases!(sync, e, slow, []);
}
