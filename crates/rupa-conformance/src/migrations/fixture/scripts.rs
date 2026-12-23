//! Generic script and plan fixtures: a body, a scripted body, a planned body and
//! their constructors.

use rupa::migrate::{
    ArtifactInput, Metadata, MigrationInfo, MigrationKind, Plan, Planned, PlannedMigration, Policy,
    Reversal,
};

use super::folded::SqlPlan;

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

/// A migration of a catalog that has every kind: one with a plan, one whose
/// plan is a script, and one whose script tells nothing of what it does.
pub enum PlanOrScript {
    /// A planned body.
    Planned(Planned<Plans>),
    /// A planned script.
    Sql(Planned<SqlPlan>),
    /// A script.
    Script(Body),
}

impl MigrationInfo for PlanOrScript {
    fn info(&self) -> &'static Metadata {
        match self {
            Self::Planned(planned) => planned.info(),
            Self::Sql(planned) => planned.info(),
            Self::Script(body) => body.info(),
        }
    }

    fn planned(&self) -> Option<Plan> {
        match self {
            Self::Planned(planned) => planned.planned(),
            Self::Sql(planned) => planned.planned(),
            Self::Script(_) => None,
        }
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
