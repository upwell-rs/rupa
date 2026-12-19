//! Behavioural test suite shared by every driver. Each driver's tests supply a
//! [`Harness`] and call [`run`]. Because the same assertions run against the
//! memory backend and real databases, passing everywhere means the backends agree.
//!
//! Cases are written once, against the async [`Executor`]. Sync drivers run them
//! through [`Blocking`], which still calls the driver's own `Executor::execute`.
//!
//! Streamed results are the exception: `Blocking` does not stream, so the
//! `rows_*` cases ([`rows`]) are emitted for both modes, and sync drivers
//! run theirs on a [`SyncHarness`] ([`run_rows_sync`]) next to the async
//! [`run_rows`].

pub mod busy;
pub mod cancelled_tx;
mod case_insensitive;
pub mod concurrent;
pub mod database;
pub mod deadline;
pub mod fixture;
pub mod images;
mod joins;
pub mod locks;
#[cfg(feature = "migrations")]
pub mod migrations;
pub mod rows;
pub mod scripts;
pub mod shared_tx;
pub mod write_intent;

use std::fmt::Debug;
use std::future::Future;

use rupa::Dialect;
use rupa::ExecError;
use rupa::asynchronous::{Executor, Transaction, Transactional};
use rupa::core::ir::ExprNode;
use rupa::core::{Capability, DialectId, ResultError, Value};
use rupa::prelude::*;
use rupa::{IsolationLevel, TxOptions};

pub use busy::{SyncPause, busy_sync};
pub use cancelled_tx::{cancelled_pooled_begin, cancelled_pooled_row_lock, cancelled_tx_control};
pub use case_insensitive::*;
pub use concurrent::run_concurrent_upserts;
pub use database::{DatabaseHarness, run_database, run_pool_cases, run_script};
pub use fixture::{
    Blob, Document, Entry, Item, Label, MYSQL_DDL, NewNote, NewSetting, Note, NotePatch,
    POSTGRES_DDL, Price, Review, SQLITE_ATTACH, SQLITE_DDL, SetPinned, Setting, Stack, Token,
    items, prices, reviews, tokens,
};
pub use joins::{loads_on_one_checkout, loads_read_one_snapshot};
pub use locks::{
    cancelled_lock, cancelled_unlock, contended_pooled_try, dropped_pooled_lock,
    dropped_pooled_tx_lock, lock_waits, lock_waits_sync, run_locks,
};
pub use shared_tx::concurrent_owed_rollback;
pub use write_intent::{concurrent_read_then_write, concurrent_read_then_write_sync};

/// Gives the suite a fresh, empty schema per case.
pub trait Harness {
    type Exec: Executor;

    /// Drops and recreates the conformance tables, empty.
    fn reset(&mut self) -> impl Future<Output = ()>;

    fn exec(&mut self) -> &mut Self::Exec;
}

pub use rupa::asynchronous::Blocking;

/// The sync counterpart of [`Harness`], for the cases a sync driver must run
/// on its own executor rather than through [`Blocking`]: streamed results.
pub trait SyncHarness {
    type Exec: rupa::sync::Portal + rupa::sync::Transactional;

    /// Drops and recreates the conformance tables, empty.
    fn reset(&mut self);

    fn exec(&mut self) -> &mut Self::Exec;
}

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

/// Runs every case, each on a freshly reset schema. The case name is printed
/// before it runs, so a failure's captured output says which case it was.
///
/// Each case's future is boxed: held inline, one future spanning every case
/// outgrows a test thread's stack in a debug build.
pub async fn run<H: Harness>(h: &mut H) {
    macro_rules! cases {
        ($module:ident: $($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            Box::pin($module::$case(h.exec())).await;
        )*};
    }
    cases!(
        cases:
        case_insert_and_select,
        case_single_row_shapes,
        case_comparisons,
        case_three_valued_logic,
        case_in_lists,
        case_like_patterns,
        case_order_with_nulls,
        case_limit_offset,
        case_exists,
        case_update,
        case_delete,
        case_update_and_delete_through_a_table_marker,
        case_backfill_reads_rows_and_writes_them_back,
        case_json_paths,
        case_nullable_json,
        case_typed_json_round_trips,
        case_timestamps,
        case_dsl_lowering_and_eval_agree,
        case_duplicate_key_is_an_error,
        case_failed_multi_row_insert_is_atomic,
        case_generated_ids_and_returning,
        case_get_by_id,
        case_update_entity_and_patches,
        case_delete_one_and_by_id,
        case_by_id_with_borrowed_keys,
        case_by_id_refuses_a_key_its_id_cannot_hold,
        case_crud_by_a_composite_id,
        case_a_composite_key_is_unique_as_a_whole,
        case_upsert_on_a_composite_key,
        case_dsl_std_text,
        case_text_casts_keep_the_first_n_characters,
        case_dsl_std_json,
        case_bounded_values_round_trip,
        case_decimals_round_trip_exactly,
        case_decimals_order_and_filter_numerically,
        case_decimal_values_bind_in_every_statement,
        case_a_decimal_too_wide_for_its_type_fails_to_decode,
        case_upsert_inserts_then_updates,
        case_upsert_do_nothing_keeps_the_row,
        case_upsert_assignments_read_existing_and_proposed,
        case_upsert_several_rows,
        case_upsert_outcome,
        case_upsert_returning,
        case_upsert_other_keys_still_conflict,
        case_upsert_on_constraint,
        case_upsert_checks_not_null_before_the_conflict,
        case_row_count_errors_have_their_kinds,
        case_a_duplicate_key_is_a_unique_violation,
        case_a_missing_reference_is_a_foreign_key_violation,
        case_a_null_in_a_not_null_column_is_a_not_null_violation,
        case_a_failed_check_is_a_check_violation,
        case_a_column_of_another_table_is_refused,
        case_filter_struct_fields,
        case_filter_struct_over_a_join,
        case_offset_pages,
        case_paged_totals,
        case_paged_without_a_limit,
        case_paged_groups,
        case_cursor_pages,
        case_foreign_and_altered_cursors_are_refused,
        case_cursor_pages_over_a_join,
        case_cursor_pages_of_a_merged_struct,
        case_cursor_pages_over_groups,
        case_cursor_pages_of_a_child_by_its_key_alone,
        case_child_key_pages_are_stable_under_inserts,
        case_cursors_without_every_key_are_refused,
        case_count_rows_and_values,
        case_grouped_aggregates_and_having,
        case_aggregates_of_no_rows_and_nulls,
        case_aggregates_over_a_join,
        case_window_count,
        case_grouped_counts_count_groups,
        case_decimal_sums_are_exact,
        case_an_integer_sum_past_i64_is_refused,
        case_aggregate_structs,
        case_having_mixes_fields_and_aggregates,
        case_a_grouped_primary_key_determines_columns,
        case_subquery_in_and_not_in,
        case_subquery_exists,
        case_scalar_subquery,
        case_a_scalar_subquery_of_several_rows_fails,
        case_correlated_exists_and_in,
        case_correlated_scalar_subquery,
        case_correlated_update_and_delete,
        case_a_write_reading_its_target,
        case_a_correlated_write_reading_its_target,
        case_statements_built_once_bind_each_call,
        case_a_call_missing_a_value_is_refused,
    );
    cases!(
        joins:
        case_join_on_macro,
        case_join_declared_relations,
        case_join_into_merged_struct,
        case_join_query_attribute,
        case_join_self_join_aliases,
        case_join_inner,
        case_join_left,
        case_join_filter_and_order_on_joined_columns,
        case_join_self_left_join_decodes_none,
        case_join_three_sources,
        case_join_sixteen_sources,
        case_join_single_row_shapes_and_exists,
        case_model_fields_and_joins,
        case_model_filters_through_handles,
        case_model_pages,
        case_model_aggregates,
        case_model_aggregate_pages,
        case_model_queries,
        case_model_loaded,
    );
}

/// Runs the transaction cases. Needs a transactional executor.
pub async fn run_transactions<H: Harness>(h: &mut H)
where
    H::Exec: Transactional,
{
    macro_rules! cases {
        ($($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            Box::pin(tx_cases::$case(h.exec())).await;
        )*};
    }
    cases!(
        tx_commit_persists,
        tx_rollback_discards,
        tx_drop_rolls_back,
        tx_is_an_executor,
        tx_nested_rollback_keeps_outer,
        tx_nested_drop_keeps_outer,
        tx_nested_commit_outer_rollback,
        tx_closure_commits_or_rolls_back,
        tx_read_only_rejects_writes,
        tx_write_intent_reads_then_writes,
        tx_options_on_nested_are_rejected,
        tx_isolation_levels,
        tx_sequential_after_drop,
        tx_one_top_level_per_connection,
        tx_paged_counts_on_the_transaction,
    );
}

fn result_error<T: Debug, E: ExecError>(r: Result<T, E>) -> ResultError {
    match r {
        Ok(v) => panic!("expected a result error, got Ok({v:?})"),
        Err(e) => e
            .result_error()
            .cloned()
            .unwrap_or_else(|| panic!("expected a result error, got {e}")),
    }
}

mod cases;

mod tx_cases;
