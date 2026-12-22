//! Scripts that fold into the schema the database has once they ran.

use rupa::DialectId;
use rupa::migrate::{Metadata, MigrationInfo, Plan, PlannedMigration};

/// The line between two migrations of a file.
const NEXT: &str = "\n-- next\n";

/// The files for PostgreSQL: a name, and the SQL.
const POSTGRES: [(&str, &str); 7] = [
    ("tables", include_str!("postgres/tables.sql")),
    ("alter", include_str!("postgres/alter.sql")),
    ("types", include_str!("postgres/types.sql")),
    ("programs", include_str!("postgres/programs.sql")),
    ("relations", include_str!("postgres/relations.sql")),
    ("labels", include_str!("postgres/labels.sql")),
    ("expressions", include_str!("postgres/expressions.sql")),
];

/// The files for PostgreSQL that older servers can't run: the first
/// `server_version_num` that runs one, then the file.
const NEWER_POSTGRES: [(i64, (&str, &str)); 2] = [
    (
        160_000,
        ("labels_16", include_str!("postgres/labels_16.sql")),
    ),
    (
        170_000,
        (
            "expressions_17",
            include_str!("postgres/expressions_17.sql"),
        ),
    ),
];

/// A migration whose plan is one script; wrap it in `Planned`.
#[derive(Debug, Clone, Copy)]
pub struct SqlPlan(pub &'static Metadata, pub &'static str);

impl MigrationInfo for SqlPlan {
    fn info(&self) -> &'static Metadata {
        self.0
    }
}

impl PlannedMigration for SqlPlan {
    fn plan(&self) -> Plan {
        Plan::new().sql(self.1)
    }
}

/// Every sequence of scripts for `dialect` that its server runs: its name,
/// and the script of each migration. `server` is PostgreSQL's
/// `server_version_num`. Empty for a dialect whose SQL rupa doesn't read yet.
pub fn folded_scripts(
    dialect: DialectId,
    server: Option<i64>,
) -> Vec<(&'static str, Vec<&'static str>)> {
    let files: &[_] = match dialect {
        DialectId::Postgres => &POSTGRES,
        _ => &[],
    };
    let newer = NEWER_POSTGRES
        .iter()
        .filter(|(oldest, _)| server >= Some(*oldest))
        .map(|(_, file)| file);

    files
        .iter()
        .chain(newer)
        .map(|(name, sql)| (*name, sql.split(NEXT).collect()))
        .collect()
}
