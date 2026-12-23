//! The catalog check of what only SQL makes: functions, views, triggers and
//! the like.

use rupa_core::dialect::DialectId;

use super::checked::{check, up};
#[cfg(feature = "schema")]
use super::checked::{snapshot, unknown};
use super::*;
#[cfg(feature = "schema")]
use crate::ValidationError;

/// Makes a view, a table and a trigger on it that runs a function.
fn made() -> Plan {
    Plan::new()
        .create_table(authors())
        .sql("CREATE VIEW names AS SELECT name FROM authors")
        .sql("CREATE FUNCTION noted() RETURNS trigger LANGUAGE plpgsql AS 'BEGIN RETURN NEW; END'")
        .sql("CREATE TRIGGER noted AFTER INSERT ON authors FOR EACH ROW EXECUTE FUNCTION noted()")
}

/// Drops the view, the trigger and its function.
fn dropped() -> Plan {
    Plan::new()
        .sql("DROP VIEW names")
        .sql("DROP TRIGGER noted ON authors")
        .sql("DROP FUNCTION noted()")
}

/// Drops the trigger, which is gone.
fn drop_trigger() -> Plan {
    Plan::new().sql("DROP TRIGGER noted ON authors")
}

#[cfg(feature = "schema")]
fn conflict(steps: &[crate::Planned<crate::fixtures::Fixture>]) -> String {
    match check(steps, DialectId::Postgres) {
        Err(ValidationError::Conflict(conflict)) => conflict.to_string(),
        other => panic!("a conflict: {other:?}"),
    }
}

#[cfg(feature = "schema")]
#[test]
fn a_conflict_names_both_migrations() {
    let using = |later: fn() -> Plan| {
        conflict(&[
            up("1", made, None),
            up("2", dropped, None),
            up("3", later, None),
        ])
    };
    let creating = conflict(&[
        up("1", made, None),
        up(
            "2",
            || Plan::new().sql("CREATE VIEW names AS SELECT 1 AS name"),
            None,
        ),
    ]);
    let used = conflict(&[
        up("1", made, None),
        up("2", || Plan::new().sql("DROP FUNCTION noted()"), None),
    ]);

    assert_eq!(
        using(drop_trigger),
        "migration 3, step 1, line 1 (`DROP TRIGGER noted ON authors`): trigger `noted` on table `authors` was dropped by migration 2"
    );
    assert_eq!(
        using(|| Plan::new().sql("ALTER VIEW names RENAME TO titles")),
        "migration 3, step 1, line 1 (`ALTER VIEW names RENAME TO titles`): view `names` was dropped by migration 2"
    );
    assert_eq!(
        creating,
        "migration 2, step 1, line 1 (`CREATE VIEW names AS SELECT 1 AS name`): view `names` exists already, created by migration 1"
    );
    assert_eq!(
        used,
        "migration 2, step 1, line 1 (`DROP FUNCTION noted()`): function `noted()` is still used by trigger `noted` on table `authors`"
    );
}

#[cfg(feature = "schema")]
#[test]
fn a_snapshot_starts_anew_with_the_objects_it_creates() {
    let after = |second: fn() -> Plan, step: fn() -> Plan, last: fn() -> Plan| {
        [
            up("1", made, None),
            up("2", second, None),
            snapshot("2", made),
            up("3", step, None),
            up("4", last, None),
        ]
    };
    let same = || Plan::new().sql("SELECT 1");
    let view = || Plan::new().sql("CREATE VIEW names AS SELECT 1 AS name");
    let twice = after(dropped, view, same);
    let removed = after(same, dropped, drop_trigger);
    let kept = after(same, same, drop_trigger);

    assert_eq!(
        conflict(&twice),
        "migration 3, step 1, line 1 (`CREATE VIEW names AS SELECT 1 AS name`): view `names` exists already, created by migration 2"
    );
    assert_eq!(
        conflict(&removed),
        "migration 4, step 1, line 1 (`DROP TRIGGER noted ON authors`): trigger `noted` on table `authors` was dropped by migration 3"
    );
    assert!(check(&kept, DialectId::Postgres).is_ok());
    assert_eq!(unknown(&kept), []);
}

#[cfg(feature = "schema")]
#[test]
fn an_object_no_migration_creates_warns_and_passes() {
    let steps = [
        up("1", || Plan::new().create_table(authors()), None),
        up("2", drop_trigger, None),
        up(
            "3",
            || Plan::new().sql("DROP FUNCTION app.legacy(int)"),
            None,
        ),
    ];

    assert!(check(&steps, DialectId::Postgres).is_ok());
    assert_eq!(
        unknown(&steps),
        [
            (
                "2".to_owned(),
                "trigger `noted` on table `authors`".to_owned()
            ),
            ("3".to_owned(), "function `app.legacy(integer)`".to_owned())
        ]
    );
}

#[cfg(not(feature = "schema"))]
#[test]
fn nothing_in_sql_is_refused_unless_rupa_reads_it() {
    let steps = [
        up("1", made, None),
        up("2", dropped, None),
        up("3", dropped, None),
        up("4", || Plan::new().create_table(authors()), None),
        up("5", drop_trigger, None),
    ];

    for dialect in [DialectId::Postgres, DialectId::MySql, DialectId::Sqlite] {
        let checked = check(&steps, dialect);

        assert!(checked.is_ok(), "{dialect:?}: {checked:?}");
    }
}
