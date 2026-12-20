//! Migration bodies shared by the cases and by driver-specific migration tests.

use rupa::migrate::schema::{SchemaOp, Table};
use rupa::migrate::{
    ArtifactInput, Error, Metadata, MigrationInfo, MigrationKind, Plan, Planned, PlannedMigration,
    Policy, Reversal,
};
use rupa::{Execute as _, raw, select};

mod bounded;
mod classes;
mod comments;
mod constraints;
mod decimal;
mod expressions;
mod keys;
mod kinds;
mod lowering;
mod members;
mod schema;

pub use bounded::{
    Credential, add_credential_tag, create_credentials, create_stock, rename_credential_tag,
    rename_credential_tag_onto_handle, rename_stock_qty,
};
pub use classes::{
    Article, NewArticle, create_articles, create_classed_articles,
    create_classed_articles_without_extensions,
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
pub use expressions::{
    Account, NewAccount, create_accounts_indexed_by_a_foreign_column,
    create_accounts_indexed_by_a_same_named_foreign_column,
    create_accounts_indexed_by_a_volatile_function, create_accounts_indexed_by_an_aggregate,
    create_accounts_with_expression_indexes, create_accounts_with_float_expression,
    create_accounts_with_partial_index, create_accounts_with_text_expression,
};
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
pub use schema::{
    Author, Meta, Post, add_pinned, create_tables, create_tables_with_explicit_method,
    create_tables_with_gin_index, create_tables_with_text_index,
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

/// A declared script fixture using the same immutable closure as its body:
/// its first input is the up script, and a second one, if declared, the
/// down script.
#[derive(Debug, Clone, Copy)]
pub struct Body(pub &'static Metadata);

impl MigrationInfo for Body {
    fn info(&self) -> &'static Metadata {
        self.0
    }

    fn reversal(&self) -> Reversal {
        if self.0.inputs.len() > 1 {
            Reversal::Imperative
        } else {
            Reversal::Irreversible
        }
    }
}

/// A script fixture at `version`.
pub fn body(version: &'static str, sql: &'static str) -> Body {
    with_policy(version, sql, Policy::TransactionalRequired)
}

/// A script fixture with an explicit execution policy.
pub fn with_policy(version: &'static str, sql: &'static str, policy: Policy) -> Body {
    script_fixture(version, &[("body.sql", sql)], policy)
}

/// A script snapshot fixture: `sql` creates the state of every incremental
/// at or below `version`.
pub fn snapshot(version: &'static str, sql: &'static str, policy: Policy) -> Body {
    Body(Box::leak(Box::new(Metadata {
        description: "snapshot fixture",
        kind: MigrationKind::Snapshot,
        ..*with_policy(version, sql, policy).0
    })))
}

/// A reversible script fixture: `up`, undone by `down`.
pub fn reversible(
    version: &'static str,
    up: &'static str,
    down: &'static str,
    policy: Policy,
) -> Body {
    script_fixture(version, &[("body.sql", up), ("down.sql", down)], policy)
}

fn script_fixture(
    version: &'static str,
    scripts: &[(&'static str, &'static str)],
    policy: Policy,
) -> Body {
    let inputs = scripts
        .iter()
        .map(|(path, sql)| ArtifactInput::new(path, sql))
        .collect::<Vec<_>>();

    Body(Box::leak(Box::new(Metadata {
        version,
        description: "script fixture",
        policy,
        kind: MigrationKind::Incremental,
        inputs: Box::leak(inputs.into_boxed_slice()),
    })))
}

/// A scripted fixture as rupa-build generates one: its metadata declares no
/// inputs, so the script it runs is not part of its checksum.
#[derive(Debug, Clone, Copy)]
pub struct Code(pub &'static Metadata, pub &'static str);

impl MigrationInfo for Code {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

/// A scripted fixture at `version` that runs `sql` without declaring it.
pub fn code(version: &'static str, sql: &'static str, policy: Policy) -> Code {
    Code(
        Box::leak(Box::new(Metadata {
            version,
            description: "code fixture",
            policy,
            kind: MigrationKind::Incremental,
            inputs: &[],
        })),
        sql,
    )
}

/// A SQL fixture as rupa-build generates one: a planned script that also
/// declares itself as its input. Wrap it in `Planned`.
#[derive(Debug, Clone, Copy)]
pub struct Sql(pub &'static Metadata);

impl MigrationInfo for Sql {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

impl PlannedMigration for Sql {
    fn plan(&self) -> Plan {
        Plan::new().sql(self.0.inputs[0].contents)
    }
}

/// A SQL fixture at `version` whose script is `sql`.
pub fn sql(version: &'static str, sql: &'static str, policy: Policy) -> Sql {
    Sql(script_fixture(version, &[("body.sql", sql)], policy).0)
}

/// A script fixture declaring an imperative down body its `Migration` impl
/// does not provide.
#[derive(Debug, Clone, Copy)]
pub struct Undeclared(pub Body);

impl MigrationInfo for Undeclared {
    fn info(&self) -> &'static Metadata {
        self.0.info()
    }

    fn reversal(&self) -> Reversal {
        Reversal::Imperative
    }
}

/// A planned fixture whose plan comes from a function; wrap it in `Planned`.
pub struct Plans(pub &'static Metadata, pub fn() -> Plan);

impl MigrationInfo for Plans {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

impl PlannedMigration for Plans {
    fn plan(&self) -> Plan {
        (self.1)()
    }
}

/// A planned fixture with a down plan; wrap it in `Planned`.
pub struct UndonePlans(pub &'static Metadata, pub fn() -> Plan, pub fn() -> Plan);

impl MigrationInfo for UndonePlans {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

impl PlannedMigration for UndonePlans {
    fn plan(&self) -> Plan {
        (self.1)()
    }

    fn down(&self) -> Option<Plan> {
        Some((self.2)())
    }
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
