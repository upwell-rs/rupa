//! Upserts on the memory backend, where it knows less than a database.

use rupa::prelude::*;
use rupa_conformance::{NewSetting, Setting};
use rupa_core::ir::{ExprNode, Statement};
use rupa_core::query::Expect;
use rupa_core::{ConflictError, Executor as _, SqlType, Value};
use rupa_driver_memory::{MemoryDb, MemoryError};

/// The memory backend knows a constraint only by a declared unique key's
/// name. A database's own name for the primary key (`settings_pkey` on
/// PostgreSQL) is not inferred, so it names no key here.
#[test]
fn a_primary_key_constraint_name_is_not_inferred() {
    let mut db = MemoryDb::new();
    db.register::<Setting>();

    let result = insert::<Setting>()
        .value(&NewSetting::new("prod", "theme", "dark"))
        .on_constraint("settings_pkey")
        .do_nothing()
        .affected()
        .execute(&db);

    assert!(
        matches!(
            result,
            Err(MemoryError::Conflict(ConflictError::UnknownTarget))
        ),
        "{result:?}"
    );
}

/// The proposed row is checked for `NOT NULL` before its conflict is
/// handled, as PostgreSQL does: a row that breaks it is refused even when
/// the key exists, whether the action skips the row or updates columns the
/// `NULL` is not in.
#[test]
fn a_proposed_row_breaking_not_null_is_refused_on_a_conflict() {
    let mut db = MemoryDb::new();
    db.register::<Setting>();

    let row = NewSetting::new("prod", "theme", "dark");
    let upserts = [
        insert::<Setting>()
            .value(&row)
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_nothing()
            .affected(),
        insert::<Setting>()
            .value(&row)
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_update(Setting::HITS)
            .affected(),
    ];

    insert::<Setting>()
        .value(&row)
        .affected()
        .execute(&db)
        .expect("the existing row");

    for upsert in upserts {
        let Statement::Insert(mut proposed) = upsert.into_statement() else {
            panic!("an upsert is an insert");
        };
        let at = proposed
            .columns
            .iter()
            .position(|c| *c == "value")
            .expect("the insert sets the value");

        proposed.rows[0][at] = ExprNode::Param(Value::Null(SqlType::Text));

        let result = db.execute(&Statement::Insert(proposed), Expect::Affected);

        assert!(
            matches!(result, Err(MemoryError::NotNull("value"))),
            "{result:?}"
        );
    }
}
