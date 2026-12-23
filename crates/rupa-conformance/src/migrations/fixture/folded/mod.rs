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

/// The files for MySQL, as those for PostgreSQL.
const MYSQL: [(&str, &str); 6] = [
    ("tables", include_str!("mysql/tables.sql")),
    ("alter", include_str!("mysql/alter.sql")),
    ("keys", include_str!("mysql/keys.sql")),
    ("programs", include_str!("mysql/programs.sql")),
    ("tools", include_str!("mysql/tools.sql")),
    ("mixed", include_str!("mysql/mixed.sql")),
];

/// The files for SQLite, as those for PostgreSQL.
const SQLITE: [(&str, &str); 6] = [
    ("tables", include_str!("sqlite/tables.sql")),
    ("keys", include_str!("sqlite/keys.sql")),
    ("alter", include_str!("sqlite/alter.sql")),
    ("rebuild", include_str!("sqlite/rebuild.sql")),
    ("tools", include_str!("sqlite/tools.sql")),
    ("programs", include_str!("sqlite/programs.sql")),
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

/// Every sequence of scripts for `dialect`: its name, and the script of each
/// migration. Empty for a dialect whose SQL rupa doesn't read.
pub fn folded_scripts(dialect: DialectId) -> Vec<(&'static str, Vec<&'static str>)> {
    let files: &[_] = match dialect {
        DialectId::Postgres => &POSTGRES,
        DialectId::MySql => &MYSQL,
        DialectId::Sqlite => &SQLITE,
        _ => &[],
    };

    files
        .iter()
        .map(|(name, sql)| (*name, sql.split(NEXT).collect()))
        .collect()
}
