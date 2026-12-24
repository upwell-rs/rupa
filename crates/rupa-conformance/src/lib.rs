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

pub mod array_fixture;
pub mod busy;
pub mod cancelled_tx;
mod case_insensitive;
pub mod composite_fixture;
pub mod concurrent;
pub mod database;
pub mod deadline;
pub mod enum_fixture;
pub mod fixture;
pub mod images;
mod joins;
pub mod locks;
#[cfg(feature = "migrations")]
pub mod migrations;
mod nested_cases;
pub mod nested_fixture;
#[cfg(feature = "observed")]
mod observed;
mod planted;
mod row_runners;
pub mod rows;
pub mod scripts;
pub mod set_fixture;
pub mod shared_tx;
pub mod write_intent;

use std::fmt::Debug;
use std::future::Future;
use std::pin::Pin;

use rupa::Dialect;
use rupa::ExecError;
use rupa::asynchronous::{Executor, Transaction, Transactional};
use rupa::core::ir::ExprNode;
use rupa::core::{Capability, DialectId, ResultError, Value};
use rupa::prelude::*;
use rupa::{IsolationLevel, TxOptions};

pub use array_fixture::Tagged;
pub use busy::{SyncPause, busy_sync};
pub use cancelled_tx::{cancelled_pooled_begin, cancelled_pooled_row_lock, cancelled_tx_control};
pub use case_insensitive::*;
pub use concurrent::run_concurrent_upserts;
pub use database::{DatabaseHarness, run_database, run_pool_cases, run_script};
pub use enum_fixture::{DomainOrder, Order, StatusNote};
pub use fixture::{
    Blob, Cart, CartCode, CartLine, CartMark, CartOption, CartSlot, Document, Entry, File, Item,
    Label, MYSQL_DDL, NewFile, NewNote, NewSetting, Note, NotePatch, POSTGRES_DDL, Price, Review,
    SQLITE_ATTACH, SQLITE_DDL, SetPinned, Setting, SharedFile, Stack, Token, items, prices,
    reviews, tokens,
};
pub use joins::{loaded_writes_sync, loads_on_one_checkout, loads_read_one_snapshot};
pub use locks::{
    cancelled_lock, cancelled_unlock, contended_pooled_try, dropped_pooled_lock,
    dropped_pooled_tx_lock, lock_waits, lock_waits_sync, run_locks,
};
pub use nested_fixture::{Consignment, ConsignmentItem};
#[cfg(feature = "observed")]
pub use observed::{
    impatient_pool_of_one, run_observed, run_observed_checkout, run_observed_checkout_sync,
    run_observed_connection, run_observed_connection_sync, run_observed_connection_timeout,
    run_observed_initialized_connection, run_observed_script, run_observed_script_sync,
    run_observed_sync,
};
#[cfg(all(feature = "observed", feature = "migrations"))]
pub use observed::{
    run_observed_cancelled_migration, run_observed_migration, run_observed_migration_sync,
};
pub use row_runners::{
    run_pool_rows, run_pool_rows_sync, run_rows, run_rows_sync, run_run_time_text,
    run_run_time_text_sync, run_single_rows,
};
pub use set_fixture::Grant;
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

/// Runs every case, each on a freshly reset schema. The case name is printed
/// before it runs, so a failure's captured output says which case it was.
///
/// Each case's future is boxed in a frame of its own: held inline, or even
/// built in this function's frame on its way to the heap, every case's
/// future takes stack space here, which outgrows a test thread's stack in a
/// debug build.
pub async fn run<H: Harness>(h: &mut H) {
    macro_rules! cases {
        ($module:ident: $($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            boxed($module::$case, h.exec()).await;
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
        case_json_fields_round_trip_as_either_form,
        case_json_columns_take_paths_and_containment_in_either_form,
        case_json_columns_are_set_in_either_form,
        case_json_columns_are_upserted_in_either_form,
        case_a_marked_text_column_stays_a_document,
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
        case_byte_fields_round_trip_as_either_type,
        case_byte_fields_take_every_form_of_a_value,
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
        case_enums_round_trip,
        case_enums_filter,
        case_enums_sort_as_the_engine_does,
        case_an_enum_is_an_id,
        case_enums_are_set,
        case_enums_are_upserted,
        case_a_statement_built_once_binds_enums,
        case_an_unknown_label_is_a_typed_error,
        case_an_enum_is_no_cursor_key,
        case_domains_take_their_base_types_values,
        case_a_domain_over_an_enum_compares_as_the_enum,
        case_a_named_enum_never_calls_a_planted_operator,
        case_composites_round_trip,
        case_composites_filter,
        case_a_composite_is_an_id,
        case_composite_fields_must_match,
        case_a_nested_composite_is_checked_against_its_field,
        case_an_empty_composite_round_trips,
        case_a_composite_never_calls_a_planted_operator,
        case_arrays_round_trip,
        case_arrays_filter,
        case_array_filters_match_null_elements_as_postgres_does,
        case_arrays_in_every_shape,
        case_a_composite_holds_arrays_and_a_set,
        case_an_array_a_vec_cannot_hold_is_a_typed_error,
        case_sets_round_trip,
        case_sets_filter,
        case_an_earlier_set_reads_and_writes_what_it_knows,
        case_a_set_is_no_cursor_key,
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

/// The future of `case` on `exec`, built in a frame of its own and boxed:
/// the frame of the function that awaits it holds only the box.
#[inline(never)]
fn boxed<'e, E, F, C>(case: C, exec: &'e E) -> Pin<Box<F>>
where
    C: FnOnce(&'e E) -> F,
    F: Future<Output = ()>,
{
    Box::pin(case(exec))
}

/// Runs the transaction cases, then the write cases ([`run_writes`]). Needs a
/// transactional executor.
pub async fn run_transactions<H: Harness>(h: &mut H)
where
    H::Exec: Transactional,
{
    macro_rules! cases {
        ($module:ident: $($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            Box::pin($module::$case(h.exec())).await;
        )*};
    }
    cases!(
        tx_cases:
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
    run_writes(h).await;
}

/// Runs the cases of models written flat and with nested rows. Needs a
/// transactional executor, and is part of [`run_transactions`].
pub async fn run_writes<H: Harness>(h: &mut H)
where
    H::Exec: Transactional,
{
    macro_rules! cases {
        ($module:ident: $($case:ident),* $(,)?) => {$(
            h.reset().await;
            eprintln!("conformance {}", stringify!($case));
            boxed($module::$case, h.exec()).await;
        )*};
    }
    cases!(
        nested_cases:
        nested_a_flat_insert_returns_its_id,
        nested_an_insert_returns_its_id_and_writes_every_row,
        nested_an_insert_returns_its_row_with_generated_values,
        nested_inserts_return_their_ids_rows_or_count,
        nested_an_insert_of_several_rows_for_one_keeps_nothing,
        nested_an_update_writes_every_row,
    );
    cases!(
        joins:
        case_write_flat_model,
        case_write_generated_keys,
        case_write_returns_the_row_or_its_id,
        case_write_unchanged,
        case_write_adds_changes_and_removes,
        case_write_delete_keeps_filtered_rows,
        case_write_delete_keeps_rows_a_join_hides,
        case_write_reuses_a_freed_unique_value,
        case_write_a_row_of_another_parent,
        case_write_updates_or_inserts_a_supplied_key,
        case_write_composite_keys,
        case_write_failure_leaves_nothing,
        case_write_inside_a_transaction,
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
