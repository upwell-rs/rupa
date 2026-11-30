# Migrations acceptance evidence

This is the acceptance record for the migrations epic (#3, accepted in #11).
Every cell names the test that proves it, or the typed error it is refused
with. Each name can be found with `grep -rn <name> crates examples`. The
contract is [design/migrations-contract.md](design/migrations-contract.md),
and the user guide is [migrations.md](migrations.md).

## How the shared cases run

The cases in `crates/rupa-conformance/src/migrations/cases/` are compiled
twice, once per mode, and listed in `all_cases!`
(`crates/rupa-conformance/src/migrations/mod.rs`). Every SQL driver runs all
of them against a real engine. PostgreSQL and MySQL run in containers, and
SQLite runs on a file.

| Column | Driver and mode | Entry point |
|---|---|---|
| PG sync | `postgres`, native sync | `crates/rupa-driver-postgres/tests/migrations/main.rs` `migrations` (`sync::run`) |
| PG block | `postgres` through `Blocking` | same test, `asynchronous::run(&mut Blocked(pg))` |
| PG tokio | `tokio-postgres`, native async | `crates/rupa-driver-tokio-postgres/tests/migrations/main.rs` `migrations` |
| PG sqlx | sqlx PostgreSQL, async | `crates/rupa-driver-sqlx/tests/migrations/postgres.rs` `postgres` |
| My sync | `mysql`, native sync | `crates/rupa-driver-mysql/tests/migrations/main.rs` `migrations` (`sync::run`) |
| My block | `mysql` through `Blocking` | same test, `asynchronous::run(&mut Blocked(..))` |
| My sqlx | sqlx MySQL, async | `crates/rupa-driver-sqlx/tests/migrations/mysql.rs` `mysql` |
| Lite sync | `rusqlite`, native sync | `crates/rupa-driver-rusqlite/tests/migrations/main.rs` `conformance` |
| Lite block | `rusqlite` through `Blocking` | same file, `conformance_async_through_blocking` |
| Lite sqlx | sqlx SQLite, async | `crates/rupa-driver-sqlx/tests/migrations/sqlite.rs` `sqlite` |
| memory | `rupa-driver-memory` | `crates/rupa-macros/tests/ui/migration_session_memory_or_erased.rs` |
| dynamic | erased `rupa::Database` | `crates/rupa-macros/tests/ui/migration_session_memory_or_erased.rs` |

`case_` names are shared cases, and each one runs in every SQL column. A case
that needs a policy the engine refuses returns early on that engine. The
refusal is itself asserted by `case_unsupported_policy_is_rejected_before_bootstrap`.

Each cell uses one of these marks:

- **yes**: a passing test proves the cell. **yes (new)** means this
  acceptance pass added the test.
- **refused: `<error>`**: the contract excludes the cell, and a test asserts
  the typed refusal.
- **n/a**: the scenario does not exist in that mode. The reason is given
  below the table.
- **deferred**: the contract included the cell, and the owner deferred it to
  a follow-up issue (see [Decisions](#decisions)).

## Matrix

| # | Scenario | Evidence | PG sync | PG block | PG tokio | PG sqlx | My sync | My block | My sqlx | Lite sync | Lite block | Lite sqlx | memory | dynamic |
|---|---|---|---|---|---|---|---|---|---|---|---|---|---|---|
| 1 | Simultaneous first bootstrap runs user work once | `case_concurrent_first_runners_execute_once`, `case_concurrent_fresh_runners_run_a_snapshot_once` | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | refused | deferred |
| 2 | Exclusion holds between per-artifact commits; status sees a live runner | `case_owner_excludes_competitors_between_commits`, `case_status_sees_a_live_runner_without_waiting`, `case_apply_takes_and_closes_a_native_connection` | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | refused | deferred |
| 3 | A dropped async apply is reconciled, never replayed; a retained session is poisoned | PG tokio: `cancellation.rs` `a_dropped_apply_closes_the_connection_and_its_attempt_is_reconciled`, `a_dropped_apply_poisons_a_retained_session`, `an_abandoned_pooled_session_is_discarded`, plus `postgres_cases::an_abandoned_pooled_session_is_discarded`; sqlx: `crates/rupa-driver-sqlx/tests/migrations/cancellation.rs` | n/a | n/a | yes | yes (new) | n/a | n/a | yes (new) | n/a | n/a | yes (new) | refused | deferred |
| 4 | Crash inside a transactional body: rolled back, reconciled, then a new attempt | `case_interrupted_transactional_attempt_is_reconciled`, `case_failed_body_rolls_back_and_preserves_prior_commits`; SQLite stale claim: `ReleaseClaim` in the same case | yes | yes | yes | yes | refused: `Validation(Unsupported)` | refused: `Validation(Unsupported)` | refused: `Validation(Unsupported)` | yes | yes | yes | refused | deferred |
| 5 | Interrupted or failed nontransactional body is uncertain, blocks replay, and is recovered by assertion | `case_interrupted_body_is_uncertain`, `case_failed_body_keeps_effects_and_blocks_replay`, `case_body_refused_before_dispatch_fails_without_uncertainty`, `case_completed_recovery_records_without_running`, `case_restored_recovery_allows_a_new_apply`, `case_recovery_requires_exclusion`, `case_recovery_refuses_what_it_cannot_assert` | yes | yes | yes | yes | yes | yes | yes | refused: `Validation(Unsupported)` | refused: `Validation(Unsupported)` | refused: `Validation(Unsupported)` | refused | deferred |
| 6 | Commit-loss window: a runner that lost exclusion never records completion | PG sync: `postgres_cases::lost_advisory_lock_poisons_instead_of_committing`; PG tokio: `crates/rupa-driver-tokio-postgres/tests/migrations/lock_loss.rs`; My sync: `mysql_cases::lost_named_lock_poisons_instead_of_completing`; sqlx: `crates/rupa-driver-sqlx/tests/migrations/lock_loss.rs`; SQLite claim: `case_renaming_into_reserved_names_cannot_commit`, `case_scripts_cannot_escape_the_runner`, `failures::failed_commit_releases_sqlite_writer_lock_before_returning` | yes | n/a | yes (new) | yes (new) | yes | n/a | yes (new) | yes | yes | yes | refused | deferred |
| 7 | Baselines: snapshot start, adoption, and the coverage boundary | `snapshots.rs` (10 cases), `adoption.rs` (3 cases) | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | refused | deferred |
| 8 | Late migrations: strict refusal, permitted late run with a new rank | `ordering.rs` (5 cases), `case_missing_source_and_late_arrival_are_rejected` | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | refused | deferred |
| 9 | Reversal: newest first, suffix only, irreversible refused, uncertain down recovered | `reversal.rs` (8 cases), `case_a_revert_stops_at_the_snapshot_boundary` | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | refused | deferred |
| 10 | Artifact changes: an edited SQL script, plan or declared input is refused as `Changed` before pending work; an edited scripted body is not (its code is not checksummed) | `case_changed_applied_body_is_rejected_before_pending_work`, `case_an_edited_sql_script_is_rejected` (new), `case_an_edited_scripted_body_keeps_its_checksum` (new), `case_changed_plan_is_reported_as_changed_history`, `case_covered_sources_must_stay_unchanged_and_present`, `case_another_dialects_lowering_never_changes_an_applied_checksum`, `case_status_reports_every_history_mismatch` | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | refused | deferred |
| 11 | SQL and Rust bodies in one catalog and one history | `case_mixed_apply_records_history_and_never_replays` (transactional engines); MySQL Rust bodies: `case_interrupted_body_is_uncertain` (`InterruptedAutocommit`), `mysql_cases::rust_bodies_run_typed_queries_without_a_transaction`; `case_planned_and_sql_down_bodies_run_as_checksummed` | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | refused | deferred |
| 12 | Full replay and snapshot plus tail reach the same schema and data | `case_snapshot_and_replay_reach_the_same_schema_and_data` (new; compares columns, NOT NULL columns, indexes and default-dependent data), `case_snapshot_and_replay_reach_the_same_state` | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | refused | deferred |
| 13 | Reports show execution order, coverage and recovery state | `case_reports_show_the_actual_order_and_the_coverage` (new), `case_status_reports_attempts_and_leaves_them_running`, `case_assertion_commands_keep_their_audit_and_refuse_without_writing` | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | yes (new) | refused | deferred |
| 14 | Alternate drivers of one engine share one lock and one history | see [Interoperability](#interoperability) | yes | n/a | yes | yes | yes | n/a | yes | yes | n/a | yes | refused | deferred |
| 15 | A policy the engine cannot honour is refused before bootstrap | `case_unsupported_policy_is_rejected_before_bootstrap`, `case_statements_outside_transactions_need_the_policy` | yes | yes | yes | yes | yes | yes | yes | yes | yes | yes | refused | deferred |

Memory cells are refused at compile time with `E0277`: `MemoryDb` implements
neither `sync::Session` nor `asynchronous::Session`. This is the contract's
policy matrix ("Memory driver: Rejected for SQL migration conformance").

### Why some cells are n/a

- **Row 3, sync and Blocking columns.** A sync call cannot be dropped
  midway. Each `Blocking` step runs the sync call on the calling thread and
  completes when first polled, so there is no pending future to drop
  mid-body. Rows 4 and 5 cover a sync runner that
  dies.
- **Rows 6 and 14, Blocking columns.** `Blocking` uses the same sync session,
  lock and history as the sync column. These rows test the driver, not the
  mode, so they run once per driver.

### Interoperability

| Pair | Test |
|---|---|
| `postgres` sync and `tokio-postgres` | `crates/rupa-driver-postgres/tests/migrations/postgres_cases.rs` `sync_and_async_drivers_share_one_lock_and_history` |
| `postgres` sync and sqlx PostgreSQL | `crates/rupa-driver-sqlx/tests/migrations/interop.rs` `run`, called from `postgres.rs` |
| `tokio-postgres` and sqlx PostgreSQL (new) | `crates/rupa-driver-sqlx/tests/migrations/interop.rs` `run_async`, called from `postgres.rs` |
| `mysql` sync and sqlx MySQL | `interop.rs` `run`, called from `mysql.rs` |
| `rusqlite` and sqlx SQLite (shared file) | `interop.rs` `run`, called from `sqlite.rs` |

Each pair checks three things:

- each driver is refused (`Busy`) while the other owns the target;
- each driver continues the history the other wrote, without replaying it;
- both drivers read the same ranks, versions and checksums.

## Counts

There are 15 scenarios and 12 columns, which makes 180 cells.

| Mark | Cells |
|---|---|
| yes | 133 (26 of them new in this pass) |
| refused (engine policy) | 6 |
| refused (memory, compile-time) | 15 |
| n/a | 11 |
| deferred (dynamic, #135) | 15 |

## Other acceptance criteria

### Visible state in library and CLI reports

The shared case in row 13 renders through the operator commands, both
`Format::Human` and `Format::Json`, on every SQL column. It covers:

- strict late blocking;
- the actual order, `[1, 3, 2]` in status and `applied: 2` with "ran late, by
  permission";
- snapshot coverage, with its kind and provenance.

The unit tests in `crates/rupa-migrate/src/commands/tests/render.rs` pin the
rendering itself:

- `an_apply_report_shows_the_snapshot_its_coverage_and_the_actual_order`
- `a_status_shows_provenance_coverage_and_unresolved_attempts` covers
  recovered provenance, adoption coverage, running attempts and the
  unresolved blocker.
- `recovery_reports_name_the_assertion_and_keep_its_audit`

### Upwell end to end

The example is `examples/migrations/upwell`. It uses `rusqlite` sync and sqlx
SQLite async.

| Contract requirement | Test |
|---|---|
| Configuration is read before a command phase is selected | `tests/commands.rs` `the_configured_database_migrates_without_building_the_application`, `a_url_on_the_command_line_overrides_the_configured_one`, `invalid_database_configuration_is_a_usage_error` |
| Apply runs before schema-dependent components are constructed | `tests/preconstruction.rs` `schema_dependent_components_are_built_only_after_the_gate` (new): a component that queries in its factory is never built while `check` fails, and is built once, against the migrated schema, after `apply` |
| Services start only after the gate, and stay stopped on failure | `tests/startup.rs` `apply_migrates_before_the_services_that_need_the_database`, `check_stops_startup_while_migrations_are_pending`, `check_passes_once_the_schema_is_current` |
| Async mode | `tests/asynchronous.rs` `an_async_database_applies_and_provides_its_repositories` |
| Exit status | `tests/commands.rs` `a_refused_command_ends_with_rupas_exit_status` |

### Feature isolation

CI has a `features` job in `.github/workflows/ci.yml`. It enforces three
things:

- each facade feature builds alone;
- `rupa-migrate` builds with `sync`, `async`, both, and `postgres`;
- every package builds on its own features.

A new step checks the dependency tree of `rupa --no-default-features`:

- With `migrations,sqlite`, `migrations,mysql` and `migrations,postgres-sync`,
  `rupa-migrate`'s `async` feature and `rupa-core`'s `dynamic` feature are
  never enabled.
- With `migrations,sqlite` and `migrations,mysql`, `rupa-core`'s `async`
  feature is not enabled either. Nor does the tree contain tokio,
  `futures-*`, pollster or deadpool.

The async session traits return `impl Future + Send`, so the futures are not
boxed. `crates/rupa-migrate/tests/modes.rs` checks which traits each mode
exports.

## Decisions

The owner resolved these at acceptance (2026-11-29).

1. **Dynamic adaptation is not implemented.** The contract includes it:
   "Optional runtime selection adapts to the same engine", and "Feature gates
   must prove ... dynamic adaptation parity". The erased `rupa::Database`
   implements no migration `Session` (compile-fail evidence above), and
   `docs/migrations.md` lists dynamic sessions as not yet implemented.
   rupa-upwell's `Mode` requires `P::Connection: Session`, so an erased pool
   cannot be declared with migrations. **Deferred** to upwell-rs/rupa#135; the
   contract is amended to match. These are the 15 **deferred** cells.
2. **`postgres-sync` enables `rupa-core/async`.** `rupa-driver-postgres`
   depends on `rupa-driver-tokio-postgres` for its codecs, and that crate
   always enables `rupa-core`'s `async` feature. The `postgres` crate also
   wraps `tokio-postgres`, so tokio is in the tree either way. The async
   migration engine and run-time selection stay out, and the CI step above
   checks that. Pure sync with no async traits at all is true for SQLite and
   MySQL only. **Accepted.**
3. **Typed queries in an async migration body box once per query.** Async
   `Context` queries complete through rupa-core's `Awaited`, a `BoxFuture`
   (`crates/rupa-migrate/src/runner/mod.rs`). The migration protocol itself
   is unboxed. **Accepted** until `impl Trait` in associated types is stable;
   tracked in upwell-rs/rupa#127.
4. **A timeout on SQLite's writer lock is reported as `Busy`.** A
   competitor that times out on `BEGIN IMMEDIATE`, while another connection
   holds the writer lock, used to get `Error::Database(SQLITE_BUSY)`. The
   SQLite engine now maps `SQLITE_BUSY` and `SQLITE_LOCKED`, in any extended
   form, to `Error::Busy` on rusqlite and sqlx, as PostgreSQL and MySQL
   report a lock timeout, and the CLI maps it to exit status 4 (`busy`).
   **Fixed.** Evidence: `crates/rupa-driver-sqlx/tests/migrations/cancellation.rs`
   `a_dropped_apply_is_reconciled_never_replayed`, which no longer accepts a
   database error, and `crates/rupa-driver-rusqlite/tests/migrations/failures.rs`
   `a_held_writer_lock_times_out_as_busy`.
5. **There is no fault-injection test for a transactional commit whose
   reply is lost.** Completion, the attempt row and the artifact's changes
   commit in one transaction, so a reply that is lost after a successful
   commit leaves the attempt completed and nothing to reconcile. No test
   drops the reply to the commit itself. Rows 4 and 6 cover the
   neighbouring windows: rollback, a lost lock, and a failed commit.
