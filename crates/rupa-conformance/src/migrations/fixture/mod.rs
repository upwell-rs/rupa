//! Migration bodies shared by the cases and by driver-specific migration tests.

use rupa::migrate::schema::{SchemaOp, Table};
use rupa::migrate::{
    ArtifactInput, Error, Metadata, MigrationInfo, MigrationKind, Planned, Policy,
};
use rupa::{Execute as _, raw, select};

mod bounded;
mod changes;
mod classes;
mod comments;
mod constraints;
mod decimal;
mod enums;
mod expressions;
mod faulty;
mod fold;
mod folded;
mod keys;
mod kinds;
mod lowering;
mod members;
mod now_default;
mod parts;
mod portable_enums;
mod raw_now;
/// A schema to read with `read_schema`.
pub mod read;
mod scenarios;
mod schema;
mod scripts;
mod types;

pub use bounded::{
    Credential, add_credential_tag, create_credentials, create_stock, rename_credential_tag,
    rename_credential_tag_onto_note, rename_stock_qty,
};
pub use changes::{Change, Written, changes};
pub use classes::{
    Article, NewArticle, create_articles, create_classed_articles,
    create_classed_articles_without_extensions, create_hashed_articles,
};
pub use comments::{
    VAULT_LOGS, VAULTS, change_and_remove_vault_comments, comment_more_vaults,
    create_commented_vaults, create_vaults_with_a_column_comment,
    create_vaults_with_a_column_comment_of, create_vaults_with_a_table_comment,
    create_vaults_with_a_table_comment_of,
};
pub use constraints::{
    add_account_constraints, create_accounts_checked_by_a_foreign_column,
    create_accounts_checked_by_an_aggregate, create_accounts_checked_by_the_identity,
    create_accounts_then_add_a_constraint, create_accounts_then_drop_a_constraint,
    create_accounts_with_a_unique_nickname, create_accounts_with_a_unique_of_a_foreign_column,
    create_accounts_with_constraints, create_plain_accounts, drop_account_constraints,
};
pub use decimal::{
    LedgerBalance, LedgerLine, NewLedgerLine, create_ledger_balances_table,
    create_ledger_lines_table,
};
pub use enums::{Effort, Task, TaskState, create_task_state, create_tasks};
pub use expressions::{
    Account, NewAccount, create_accounts_indexed_by_a_foreign_column,
    create_accounts_indexed_by_a_same_named_foreign_column,
    create_accounts_indexed_by_a_volatile_function, create_accounts_indexed_by_an_aggregate,
    create_accounts_with_expression_indexes, create_accounts_with_float_expression,
    create_accounts_with_partial_index, create_accounts_with_text_expression,
};
pub use faulty::{Fault, Moment, async_faulty, sync_faulty};
pub use fold::{add_legacy_column, add_writer_column, create_writers, drop_writers, fold_corpus};
pub use folded::{SqlPlan, folded_scripts};
pub use keys::{Shelf, Slot, create_shelves};
pub use kinds::{
    BigText, KindDocument, KindNote, NewKindNote, Tsvector, create_big_text_table,
    create_tsvector_table,
};
pub use lowering::{
    create_accounts_folded, create_accounts_folded_changed_on, create_accounts_folded_panicking_on,
};
pub use members::{
    Member, NewMember, create_members_with_unique_cast_display,
    create_members_with_unique_lower_nick,
};
pub use now_default::{Stamp, Visit, create_stamps, create_visits, date_visits};
pub use parts::{
    CONTROL, FINAL, PLAIN_CONTROL, POSTGRES_JOURNAL, PlanOrSql, PlanOrSqlError, SQLITE_JOURNAL,
    add_and_use_a_state, create_states, three_parts, two_parts_changed, undo_three_parts,
};
pub use portable_enums::{
    Draft, Job, JobState, Work, WorkState, add_and_comment_mood, add_late, add_moods,
    change_odd_labels, create_busy_drafts, create_drafts, create_drafts_by_another_name,
    create_job_state, create_jobs, create_jobs_and_drafts, create_odd_labels, create_work_as_moved,
    drop_drafts_and_job_state, drop_jobs_and_drafts, drop_work, keep_busy, move_jobs, move_moods,
    rename_busy, rename_job_state, rename_late, restore_busy,
};
pub use raw_now::{Reading, create_readings_raw, create_readings_verbatim, repair_readings};
pub use scenarios::{Scenario, scenarios};
pub use schema::{
    Author, Meta, Post, add_pinned, create_tables, create_tables_with_explicit_method,
    create_tables_with_gin_index, create_tables_with_text_index,
};
pub use scripts::{
    Body, Code, PlanOrScript, Plans, Sql, Undeclared, UndonePlans, body, code, reversible,
    snapshot, sql, with_policy,
};

pub use types::{
    ADDRESS, Address, AddressKind, PARCEL_STATE, Parcel, ParcelState, add_and_use_a_label,
    change_address, change_parcel_state, create_address, create_address_and_parcels,
    create_parcels, drop_a_used_type, drop_address, drop_parcels, rename_address, rename_place,
    restore_street, retype_a_used_field,
};

/// Declares a fixture's metadata with its own source as the artifact closure.
macro_rules! fixture_info {
    ($version:literal, $description:literal) => {
        fixture_info!($version, $description, TransactionalRequired);
    };
    ($version:literal, $description:literal, $policy:ident) => {
        fn info(&self) -> &'static Metadata {
            const INFO: Metadata = Metadata {
                version: $version,
                description: $description,
                policy: Policy::$policy,
                kind: MigrationKind::Incremental,
                inputs: &[ArtifactInput::new("fixture.rs", include_str!("mod.rs"))],
            };

            &INFO
        }
    };
}

/// Metadata of a planned Rust migration: no inputs, its plan is its identity.
pub fn planned(version: &'static str) -> &'static Metadata {
    planned_with(version, Policy::TransactionalRequired)
}

/// Planned metadata with an explicit execution policy.
pub fn planned_with(version: &'static str, policy: Policy) -> &'static Metadata {
    Box::leak(Box::new(Metadata {
        version,
        description: "planned fixture",
        policy,
        kind: MigrationKind::Incremental,
        inputs: &[],
    }))
}

rupa::migrate::sql_migration! {
    /// Creates notes using an embedded SQL source.
    pub struct CreateNotes {
        version: "1",
        description: "create notes",
        up: "create_notes.sql",
        down: "create_notes.down.sql",
    }
}

/// The typed result read by [`Normalize`].
#[derive(rupa::Entity)]
#[entity(table = "notes")]
struct Note {
    #[id]
    id: i64,
    title: String,
}

/// Compiled Rust migration that transforms typed query results between SQL steps.
#[derive(Debug)]
pub struct Normalize;

impl MigrationInfo for Normalize {
    fixture_info!("2", "normalize note titles in Rust");
}

rupa::migrate::migration_catalog! {
    /// A statically dispatched SQL/Rust catalog.
    pub enum Mixed, error MixedError {
        Schema(Planned<CreateNotes>),
        Rust(Normalize),
    }
}

/// A migration with an application-specific error distinct from the driver's error.
pub struct ApplicationFailure;

impl MigrationInfo for ApplicationFailure {
    fixture_info!("2", "application error");
}

rupa::migrate::migration_catalog! {
    /// Heterogeneous static errors do not require boxing the migration body.
    pub enum Failing, error FailingError {
        Sql(Planned<CreateNotes>),
        Custom(ApplicationFailure),
    }
}

/// Uses the typed-query surface to attempt transaction control.
pub struct RawCommit;

impl MigrationInfo for RawCommit {
    fixture_info!("1", "raw control");
}

/// Drops the journal through `Context::schema`, which the script grammar
/// must refuse before dispatch, under the given policy.
pub struct ReservedSchema(pub Policy);

impl MigrationInfo for ReservedSchema {
    fn info(&self) -> &'static Metadata {
        const INPUTS: &[ArtifactInput] =
            &[ArtifactInput::new("fixture.rs", include_str!("mod.rs"))];

        const fn info(policy: Policy) -> Metadata {
            Metadata {
                version: "1",
                description: "reserved schema operation",
                policy,
                kind: MigrationKind::Incremental,
                inputs: INPUTS,
            }
        }

        const TRANSACTIONAL: Metadata = info(Policy::TransactionalRequired);
        const NON_TRANSACTIONAL: Metadata = info(Policy::NonTransactional);

        match self.0 {
            Policy::TransactionalRequired => &TRANSACTIONAL,
            Policy::NonTransactional => &NON_TRANSACTIONAL,
        }
    }
}

/// Panics after transactional DDL to exercise rollback on session destruction.
pub struct Interrupted;

impl MigrationInfo for Interrupted {
    fixture_info!("1", "interruption");
}

/// Panics after a nontransactional statement, whose effect then survives.
pub struct InterruptedAutocommit;

impl MigrationInfo for InterruptedAutocommit {
    fixture_info!("1", "nontransactional interruption", NonTransactional);
}

/// A scripted migration mixing schema operations with arbitrary steps.
pub struct Scripted(pub &'static Metadata);

impl MigrationInfo for Scripted {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

/// Emits every fixture body for one mode: `.await` follows each context call
/// in async mode only, so both modes run identical bodies.
macro_rules! bodies {
    ([$($async:tt)*] [$($await:tt)*]) => {
        impl<S: Session> Migration<S> for Body {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.script(self.0.inputs[0].contents) $($await)*
            }

            $($async)* fn down(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.script(self.0.inputs[1].contents) $($await)*
            }
        }

        impl<S: Session> Migration<S> for Code {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.script(self.1) $($await)*
            }
        }

        impl<S: Session> Migration<S> for PlanOrScript {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                match self {
                    Self::Planned(planned) => planned.up(context) $($await)*,
                    Self::Sql(planned) => planned.up(context) $($await)*,
                    Self::Script(body) => body.up(context) $($await)*,
                }
            }
        }

        impl<S: Session> Migration<S> for Undeclared {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                self.0.up(context) $($await)*
            }
        }

        impl<S: Session> Migration<S> for Normalize {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                let notes = select::<Note>().all().execute(context) $($await)*?;

                for note in notes {
                    let title = note.title.trim().to_uppercase();

                    raw()
                        .sql("UPDATE notes SET title = ")
                        .bind(title)
                        .sql(" WHERE id = ")
                        .bind(note.id)
                        .affected()
                        .execute(context) $($await)*?;
                }

                Ok(())
            }
        }

        impl<S: Session> Migration<S> for ApplicationFailure {
            type Error = std::io::Error;

            $($async)* fn up(&self, _: &mut Context<'_, S>) -> Result<(), Self::Error> {
                Err(std::io::Error::other("application rejected migration"))
            }
        }

        impl<S: Session> Migration<S> for RawCommit {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.script("CREATE TABLE marker(id INTEGER)") $($await)*?;
                raw().sql("COMMIT").affected().execute(context) $($await)*?;

                Ok(())
            }
        }

        impl<S: Session> Migration<S> for ReservedSchema {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                let journal = rupa::core::ir::TableRef::new("_rupa_migrations");

                context.schema(&SchemaOp::DropTable(journal)) $($await)*
            }
        }

        impl<S: Session> Migration<S> for Interrupted {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.script("CREATE TABLE lost(id INTEGER)") $($await)*?;

                panic!("injected migration interruption");
            }
        }

        impl<S: Session> Migration<S> for InterruptedAutocommit {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.script("CREATE TABLE survived(id INTEGER)") $($await)*?;

                panic!("injected nontransactional interruption");
            }
        }

        impl<S: Session> Migration<S> for Scripted {
            type Error = Error<S::Error>;

            $($async)* fn up(&self, context: &mut Context<'_, S>) -> Result<(), Self::Error> {
                context.schema(&SchemaOp::CreateTable(Table::of::<Author>())) $($await)*?;
                context.script("INSERT INTO authors (name) VALUES ('grace')") $($await)*
            }
        }
    };
}

/// The fixtures' sync bodies.
mod sync_bodies {
    use rupa::migrate::sync::{Context, Migration, Session};

    use super::*;

    bodies!([] []);
}

/// The fixtures' async bodies.
mod async_bodies {
    use rupa::migrate::asynchronous::{Context, Migration, Session};

    use super::*;

    bodies!([async] [.await]);
}
