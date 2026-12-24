//! Migration cases shared by every driver with a migration session, in both
//! execution modes. Each case is written once and compiled against
//! `rupa::migrate::sync` and `rupa::migrate::asynchronous`, whose identical
//! names make the same source valid in either mode. A driver's tests supply a
//! [`sync::Harness`] over a real target and call [`sync::run`], and run the
//! async contracts through [`asynchronous::Blocked`].

use rupa::migrate::{ApplyReport, Catalog, MigrationInfo, VersionScheme};

/// Runs every listed case, each on a
/// freshly reset target, printing its name first so a failure's captured
/// output says which case it was.
macro_rules! cases {
    ($mode:literal, $h:ident, $($module:ident: [$($case:ident),* $(,)?]),* $(,)?) => {$($(
        $h.reset();
        eprintln!("migration conformance {} {}", $mode, stringify!($case));
        $module::$case($h);
    )*)*};
}

/// Every case, grouped by module, in run order.
macro_rules! all_cases {
    ($mode:literal, $h:ident) => {
        cases!(
            $mode,
            $h,
            history: [
                case_mixed_apply_records_history_and_never_replays,
                case_failed_body_rolls_back_and_preserves_prior_commits,
                case_changed_applied_body_is_rejected_before_pending_work,
                case_an_edited_scripted_body_keeps_its_checksum,
                case_an_edited_sql_script_is_rejected,
                case_missing_source_and_late_arrival_are_rejected,
                case_unmanaged_objects_are_never_a_fresh_target,
                case_incompatible_reserved_metadata_is_preserved,
                case_inspection_does_not_initialize_history,
                case_version_scheme_cannot_change,
                case_unsupported_policy_is_rejected_before_bootstrap,
                case_malformed_planned_sql_is_rejected_before_bootstrap,
                case_application_errors_keep_their_types,
            ],
            inspection: [
                case_inspection_never_initializes_a_target,
                case_status_and_plan_report_without_writing,
                case_status_sees_a_live_runner_without_waiting,
                case_status_reports_attempts_and_leaves_them_running,
                case_status_reports_every_history_mismatch,
            ],
            ordering: [
                case_pending_versions_run_in_version_order,
                case_strict_apply_refuses_a_late_version_before_running_it,
                case_permitted_late_version_runs_last_with_a_new_rank,
                case_a_failed_permitted_run_still_reports_its_late_commits,
                case_late_permission_never_lifts_other_blockers,
            ],
            reversal: [
                case_revert_to_a_version_undoes_the_newest_installations_first,
                case_a_revert_that_is_not_a_suffix_is_refused_before_any_down,
                case_undoing_the_last_installation_makes_it_late_again,
                case_an_irreversible_installation_refuses_the_whole_revert,
                case_a_failed_down_keeps_earlier_undos_and_reports_the_rest,
                case_planned_and_sql_down_bodies_run_as_checksummed,
                case_a_declared_down_without_a_body_rolls_back,
                case_an_uncertain_down_is_recovered_like_an_up,
            ],
            snapshots: [
                case_a_fresh_target_runs_the_snapshot_then_the_tail,
                case_the_target_version_selects_the_snapshot_and_replay_skips_it,
                case_a_managed_target_never_runs_a_newer_snapshot,
                case_only_a_never_initialized_journal_starts_from_a_snapshot,
                case_snapshot_and_replay_reach_the_same_state,
                case_snapshot_and_replay_reach_the_same_schema_and_data,
                case_work_added_at_or_below_a_snapshot_is_uncovered,
                case_covered_sources_must_stay_unchanged_and_present,
                case_a_revert_stops_at_the_snapshot_boundary,
                case_an_uncertain_snapshot_is_recovered_never_replayed,
            ],
            adoption: [
                case_an_unmanaged_target_is_adopted_without_running_bodies,
                case_adoption_needs_an_unmanaged_target_a_reason_and_coverage,
                case_an_adopted_boundary_refuses_uncovered_work_and_deeper_reverts,
            ],
            commands_cases: [
                case_inspection_commands_never_write_or_run_bodies,
                case_commands_apply_and_revert_through_the_library_engine,
                case_assertion_commands_keep_their_audit_and_refuse_without_writing,
                case_reports_show_the_actual_order_and_the_coverage,
                case_offline_commands_never_connect,
            ],
            schema: [
                case_planned_schema_creates_entity_tables,
                case_text_indexes_work_or_fail_typed_before_acquisition,
                case_gin_indexes_build_on_postgres_and_fail_typed_elsewhere,
                case_explicit_index_methods_use_each_dialects_syntax,
                case_changed_plan_is_reported_as_changed_history,
                case_scripted_migrations_run_schema_operations,
                case_ordinary_renames_and_indexes_work,
            ],
            expressions: [
                case_expression_unique_indexes_enforce_on_every_engine,
                case_text_expression_indexes_work_or_fail_typed_before_acquisition,
                case_partial_indexes_work_or_fail_typed_before_acquisition,
                case_expressions_ddl_cannot_hold_fail_typed_before_acquisition,
                case_float_literals_in_index_expressions_stay_floats,
                case_another_dialects_lowering_never_changes_an_applied_checksum,
                case_a_lowering_panicking_on_the_target_is_a_typed_error,
            ],
            members: [
                case_a_unique_lower_of_bounded_text_enforces_on_every_engine,
                case_a_unique_bounded_cast_enforces_on_every_engine_by_its_prefix,
            ],
            constraints: [
                case_created_constraints_enforce_on_every_engine,
                case_constraints_alter_or_fail_typed_before_acquisition,
                case_unique_constraints_over_text_work_or_fail_typed_before_acquisition,
                case_checks_ddl_cannot_hold_fail_typed_before_acquisition,
                case_a_unique_of_another_entitys_column_is_refused_before_acquisition,
                case_checks_over_the_identity_work_or_fail_typed_before_acquisition,
            ],
            comments: [
                case_comments_are_stored_changed_and_removed,
                case_comments_are_stored_changed_and_removed_nontransactionally,
            ],
            comment_limits: [
                case_preflight_refuses_comments_that_are_too_long,
                case_preflight_refuses_comment_characters_mysql_cannot_keep,
            ],
            classes: [
                case_typed_json_round_trips_through_a_planned_table,
                case_hash_indexes_build_on_json_columns_of_either_form,
                case_operator_class_indexes_apply_and_serve_queries,
                case_operator_classes_need_the_plan_to_create_their_extension,
            ],
            kinds: [
                case_a_kind_stored_everywhere_applies_on_every_dialect,
                case_a_kind_round_trips_through_an_entity_on_every_dialect,
                case_a_postgres_only_kind_fails_typed_elsewhere_before_acquisition,
            ],
            enums: [
                case_enum_columns_apply_and_round_trip_on_every_dialect,
            ],
            portable_enums: [
                case_an_enum_changes_with_its_columns_on_every_engine,
                case_an_enum_is_known_however_the_target_got_there,
                case_a_renamed_label_reverts_with_its_rows,
                case_labels_keep_their_quotes_and_backslashes,
            ],
            enum_columns: [
                case_an_enum_step_refuses_a_column_that_isnt_as_planned,
                case_a_renamed_label_changes_the_default,
                case_the_rest_of_a_mysql_enum_column_survives,
                case_a_mysql_key_from_an_unknown_column_holds,
                case_an_interrupted_rename_is_finished_by_the_next_apply,
            ],
            enum_reach: [
                case_an_enum_changes_whatever_snapshot_a_target_starts_from,
                case_an_enum_changes_in_the_tables_of_a_snapshot_in_sql,
                case_a_label_renamed_to_itself_keeps_its_rows,
                case_a_dropped_enum_lets_go_of_its_sets,
                case_an_enum_by_two_names_changes_every_column,
                case_an_enum_step_warns_of_columns_it_may_miss,
                case_an_enum_changes_on_a_table_no_plan_makes,
            ],
            types: [
                case_type_steps_create_and_change_types_on_postgres,
                case_postgres_refuses_what_its_type_steps_cannot_do,
                case_dropping_a_used_type_is_refused_before_acquisition,
                case_a_composites_steps_warn_where_they_run_nothing,
                case_a_composite_column_fails_typed_elsewhere_before_acquisition,
            ],
            keys: [
                case_composite_keys_apply_and_enforce_on_every_dialect,
            ],
            bounded: [
                case_bounded_bytes_key_index_and_round_trip_on_every_dialect,
                case_oversized_values_are_refused_on_every_dialect,
            ],
            renames: [
                case_a_fixed_length_column_renames_with_its_check,
                case_a_user_check_on_a_renamed_column_is_never_rewritten,
                case_a_failed_checked_rename_leaves_the_column_as_it_was,
            ],
            decimal: [
                case_decimal_columns_apply_and_round_trip_on_every_dialect,
                case_a_decimal_too_wide_for_sqlite_fails_typed_before_acquisition,
            ],
            now_default: [
                case_a_default_of_now_compares_with_bound_values,
                case_a_default_of_now_is_added_or_fails_typed_before_acquisition,
            ],
            raw_now: [case_a_raw_current_time_is_refused_kept_or_repaired],
            read_schema: [
                case_an_empty_database_has_an_empty_schema,
                case_reading_stays_below_the_jit_limit,
                case_everything_a_database_declares_is_read,
                case_reading_leaves_the_history_tables_out,
                case_a_not_null_that_was_never_checked_does_not_count,
                case_reading_runs_no_planted_operator,
                case_a_failed_catalog_query_reports_the_drivers_error,
                case_a_session_inside_a_run_refuses_to_read,
                case_a_foreign_key_names_another_database,
            ],
            fold: [
                case_folded_plans_read_as_the_database_after_every_migration,
                case_folded_scripts_read_as_the_database_after_every_migration,
                case_schema_changes_read_as_the_database_and_revert,
                case_the_check_refuses_nothing_the_database_runs,
                case_a_conflict_is_refused_before_acquisition,
                case_a_name_no_migration_creates_warns_and_is_sent,
            ],
            timeouts: [
                case_session_timeouts_bound_the_run_and_are_restored,
                case_a_lock_wait_timeout_fails_the_attempt,
                case_a_statement_timeout_fails_the_attempt,
            ],
            exclusion: [
                case_owner_excludes_competitors_between_commits,
                case_concurrent_first_runners_execute_once,
                case_concurrent_fresh_runners_run_a_snapshot_once,
                case_apply_takes_and_closes_a_native_connection,
            ],
            recovery: [
                case_interrupted_transactional_attempt_is_reconciled,
                case_completed_recovery_records_without_running,
                case_restored_recovery_allows_a_new_apply,
                case_recovery_requires_exclusion,
                case_recovery_refuses_what_it_cannot_assert,
            ],
            parts: [
                case_a_label_is_added_and_used_in_one_migration,
                case_an_unfinished_migration_holds_back_everything_else,
                case_a_completed_recovery_ends_an_unfinished_migration,
                case_a_restored_recovery_starts_an_unfinished_migration_over,
                case_an_undone_migration_in_parts_runs_from_its_first_part,
                case_a_journal_from_before_parts_takes_them,
                case_commits_change_nothing_outside_a_transaction,
            ],
            part_faults: [
                case_a_run_that_dies_anywhere_is_continued,
                case_a_run_that_loses_its_connection_anywhere_is_continued,
                case_a_continued_run_reports_its_own_attempt,
                case_a_part_that_fails_is_run_again,
                case_a_part_whose_commit_is_refused_is_run_again,
                case_a_part_the_journal_cannot_record_rolls_back,
                case_a_part_whose_backend_dies_in_its_commit_is_run_again,
            ],
            control: [
                case_scripts_cannot_escape_the_runner,
                case_raw_queries_cannot_escape_the_runner,
                case_schema_operations_cannot_touch_reserved_tables,
                case_catalog_shadows_do_not_reach_runner_checks,
                case_renaming_into_reserved_names_cannot_commit,
                case_quoted_semicolons_and_routine_bodies_stay_in_their_statement,
                case_a_script_after_legacy_strings_is_refused,
                case_a_statement_after_legacy_strings_in_one_script_is_refused,
            ],
            planted: [case_the_journal_runs_no_planted_operator],
            nontransactional: [
                case_policies_apply_in_catalog_order_once,
                case_failed_body_keeps_effects_and_blocks_replay,
                case_interrupted_body_is_uncertain,
                case_statements_outside_transactions_need_the_policy,
                case_body_refused_before_dispatch_fails_without_uncertainty,
            ],
        )
    };
}

pub mod asynchronous;
pub mod bounds;
pub mod fixture;
pub mod sync;

/// Inspection and setup of a migration target, independent of the mode. A run
/// that is to die has a thread of its own, which shares it.
pub trait Target: Sync {
    /// Empties the target's owned namespace.
    fn reset(&mut self);

    /// Runs setup SQL on an independent connection, outside any migration.
    fn execute(&self, sql: &str);

    /// The single integer `sql` selects, read on an independent connection.
    fn count(&self, sql: &str) -> i64;

    /// Whether the owned namespace holds a table named `name`.
    fn table_exists(&self, name: &str) -> bool;

    /// Scripts this engine must refuse beyond the shared ones.
    fn forbidden_scripts(&self) -> &'static [&'static str];

    /// Statements that run against the `notes (id, title)` table this engine
    /// refuses inside a transaction, such as concurrent index creation. Only
    /// read when the session supports nontransactional bodies.
    fn outside_transaction_script(&self) -> &'static str {
        ""
    }
}

fn catalog<M: MigrationInfo>(entries: &[M]) -> Catalog<'_, M> {
    Catalog::new("primary", VersionScheme::Numbered, entries).expect("valid catalog")
}

fn versions(report: &ApplyReport) -> Vec<String> {
    report.applied.iter().map(ToString::to_string).collect()
}
