//! What a check of a catalog makes of SQL: it follows what it can read, and
//! refuses nothing a database may run.

use crate::fold::{Context, Mode, Unknown};
use crate::script::split_script;
use crate::{Engine, FoldErrorKind, Plan, SchemaObject};

/// SQL a target may run however it came to its schema.
const SCRIPT: &str = "
    CREATE SCHEMA app;
    CREATE TYPE mood AS ENUM ('a', 'b');
    CREATE DOMAIN email AS text DEFAULT 'none' NOT NULL;
    CREATE TABLE IF NOT EXISTS teams (id int PRIMARY KEY, name text UNIQUE);
    CREATE TABLE users (id serial PRIMARY KEY, team int REFERENCES teams, m mood, mail email,
        n int, twice int GENERATED ALWAYS AS (n * 2) STORED, CHECK (n > 0));
    CREATE INDEX IF NOT EXISTS users_team ON public.users (team) WHERE n > 1;
    ALTER TABLE users ADD COLUMN IF NOT EXISTS extra int, ADD UNIQUE (n);
    ALTER TABLE public.users DROP COLUMN n CASCADE;
    ALTER TABLE users ADD COLUMN n int, ADD twice int, ADD UNIQUE (n);
    ALTER TYPE mood ADD VALUE IF NOT EXISTS 'c' BEFORE 'b';
    ALTER TYPE public.mood ADD VALUE 'd';
    DROP TYPE mood CASCADE;
    ALTER TABLE users ADD COLUMN m int;
    CREATE TYPE mood AS (a int);
    ALTER TYPE mood ADD ATTRIBUTE b email;
    DROP DOMAIN email CASCADE;
    ALTER TABLE users ADD mail text;
    ALTER TYPE mood ADD ATTRIBUTE b int;
    ALTER TABLE users SET SCHEMA app;
    CREATE TABLE users (id int PRIMARY KEY);
    DROP SCHEMA app CASCADE;
    CREATE SCHEMA app;
    CREATE TABLE app.users (id int);
    CREATE TEMP TABLE teams (id int);
    DROP TABLE teams;
    DROP TABLE teams CASCADE;
    CREATE TABLE teams (id int);
    ALTER TABLE users ALTER id SET DEFAULT 1, DROP CONSTRAINT IF EXISTS users_pkey;
    ALTER TABLE users ADD PRIMARY KEY (id);
    DROP TABLE IF EXISTS users, missing";

/// Folds `plans` as a check of PostgreSQL does.
pub(super) fn check(plans: &[Plan]) -> Result<Context<usize>, FoldErrorKind<usize>> {
    check_on(Engine::Postgres, plans)
}

/// Folds `plans` as a check of `engine` does, each named by its position.
pub(super) fn check_on(
    engine: Engine,
    plans: &[Plan],
) -> Result<Context<usize>, FoldErrorKind<usize>> {
    let mut context = Context::new(engine, Mode::Check);

    for (index, plan) in plans.iter().enumerate() {
        context
            .plan(&(index + 1), plan, &[])
            .map_err(|error| *error.kind)?;
    }

    Ok(context)
}

/// Plans of one script each.
pub(super) fn scripts(scripts: &[&'static str]) -> Vec<Plan> {
    scripts.iter().map(|sql| Plan::new().sql(sql)).collect()
}

/// Checks `script` on `engine` from each of its statements on, as if only
/// they ran, and with `unreadable` before each, every second or every third.
pub(super) fn assert_never_refused(engine: Engine, script: &'static str, unreadable: &'static str) {
    let statements: Vec<_> = split_script(script, engine.dialect())
        .expect("the script splits")
        .into_iter()
        .map(|range| &script[range])
        .collect();

    for start in 0..statements.len() {
        for opaque in [usize::MAX, 1, 2, 3] {
            let plans: Vec<_> = statements[start..]
                .iter()
                .enumerate()
                .map(|(index, sql)| {
                    if (index + 1) % opaque == 0 {
                        Plan::new().sql(unreadable).sql(sql)
                    } else {
                        Plan::new().sql(sql)
                    }
                })
                .collect();

            if let Err(refused) = check_on(engine, &plans) {
                panic!("from {}: {refused:?}", statements[start]);
            }
        }
    }
}

/// A table without a schema.
pub(super) fn table(name: &str) -> SchemaObject {
    SchemaObject::Table {
        schema: None,
        name: name.to_owned(),
    }
}

#[test]
fn no_run_the_database_takes_is_refused_from_any_statement_on() {
    assert_never_refused(Engine::Postgres, SCRIPT, "DO $$ BEGIN NULL; END $$");
}

#[test]
fn what_sql_dropped_or_made_is_followed() {
    let dropped = check(&scripts(&[
        "CREATE TABLE a (id int, x int)",
        "ALTER TABLE a DROP COLUMN x",
        "CREATE INDEX i ON a (x)",
    ]));
    let made = check(&scripts(&[
        "CREATE TABLE a (id int)",
        "CREATE TABLE a (id int)",
    ]));
    let unknown = check(&scripts(&[
        "ALTER TABLE legacy ADD x int",
        "INSERT INTO b SELECT 1",
    ]))
    .expect("nothing is refused");

    assert!(
        matches!(dropped, Err(FoldErrorKind::Dropped { by: 2, .. })),
        "{dropped:?}"
    );
    assert!(
        matches!(made, Err(FoldErrorKind::Exists { by: 1, .. })),
        "{made:?}"
    );
    assert_eq!(unknown.unknown, [Unknown::Name(table("legacy"))]);
}

#[test]
fn what_cant_be_read_makes_the_rest_uncertain() {
    for opaque in [
        "DO $$ BEGIN NULL; END $$",
        "CREATE TABLE b AS SELECT 1",
        "SELECT app.setup()",
        "INSERT INTO a SELECT app.setup()",
        "SELECT 1; COMMIT",
        "CREATE TEMP TABLE x AS SELECT app.setup()",
        "CREATE TEMP TABLE x AS EXECUTE setup",
        "SELECT app.setup() INTO TEMP x",
        "CREATE MATERIALIZED VIEW x AS SELECT app.setup()",
        "WITH x AS (SELECT app.setup()) SELECT 1",
        "SET LOCAL SCHEMA 'app'",
        "DROP SCHEMA IF EXISTS app CASCADE",
        "CREATE SCHEMA app",
        "SET LOCAL search_path = app",
    ] {
        let context = check(&scripts(&[
            "CREATE TABLE a (id int); DROP TABLE a",
            opaque,
            "DROP TABLE a",
            "ALTER TABLE unknown ADD x int",
        ]))
        .unwrap_or_else(|refused| panic!("{opaque}: {refused:?}"));

        assert_eq!(context.unknown, [], "{opaque}");
    }
}

#[test]
fn nothing_after_a_new_search_path_is_followed_in_its_migration() {
    let context = check(&[
        Plan::new().sql("CREATE TABLE a (id int)"),
        Plan::new()
            .sql("SET LOCAL search_path = app; CREATE TABLE a (id int); CREATE TABLE b (id int)")
            .drop_table(rupa_core::ir::TableRef::new("a")),
        Plan::new().sql("CREATE TABLE b (id int); DROP TABLE a"),
        Plan::new().sql("CREATE TABLE a (id int)"),
    ]);

    assert!(context.is_ok(), "{context:?}");
}

#[test]
fn a_temporary_table_hides_the_table_of_its_name() {
    let known = "CREATE TABLE a (id int, x int)";
    let dropped = check(&scripts(&[
        known,
        "CREATE TEMP TABLE a (y int) ON COMMIT DROP; DROP TABLE a; ALTER TABLE a DROP COLUMN x",
        "ALTER TABLE a DROP COLUMN x",
    ]));
    let left = check(&scripts(&[
        known,
        "CREATE TEMP TABLE a (y int)",
        "DROP TABLE a",
        "ALTER TABLE a DROP COLUMN x",
    ]));

    assert!(
        matches!(dropped, Err(FoldErrorKind::Dropped { by: 2, .. })),
        "{dropped:?}"
    );
    assert!(left.is_ok(), "{left:?}");
}

#[test]
fn a_temporary_table_leaves_the_uncertain_table_of_its_name() {
    let added = "ALTER TABLE a ADD x int";
    let twice = check(&scripts(&[
        "CREATE TABLE a (id int)",
        "DO $$ BEGIN NULL; END $$",
        "CREATE TEMP TABLE a (y int); DROP TABLE a",
        added,
        added,
    ]));

    assert!(
        matches!(twice, Err(FoldErrorKind::Exists { by: 4, .. })),
        "{twice:?}"
    );
}

#[test]
fn a_name_in_public_may_be_another_than_the_one_without_a_schema() {
    let context = check(&scripts(&[
        "CREATE TABLE a (id int)",
        "CREATE TABLE public.a (id int)",
        "DROP TABLE a",
        "ALTER TABLE public.a ADD x int",
        "DROP TABLE public.a",
    ]));

    assert!(context.is_ok(), "{context:?}");
}
