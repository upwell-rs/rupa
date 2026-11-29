//! Advisory-lock statements, per dialect: every action, with the key always
//! bound.

use std::fmt::Write as _;

use rupa_core::ir::{LockScope, LockStatement, LockWait, Statement};
use rupa_core::lock::{LockKey, LockNamespace};
use rupa_core::{Capability, Dialect, MySql, Postgres, Sqlite};
use rupa_sql::{RenderError, render, render_cached};

const STACK: LockNamespace = LockNamespace::new("stack");

fn statements() -> [(&'static str, LockStatement); 5] {
    let key = LockKey::new(STACK, 42);

    [
        (
            "transaction, wait",
            LockStatement::acquire(key, LockScope::Transaction, LockWait::Block),
        ),
        (
            "transaction, try",
            LockStatement::acquire(key, LockScope::Transaction, LockWait::Try),
        ),
        (
            "session, wait",
            LockStatement::acquire(key, LockScope::Session, LockWait::Block),
        ),
        (
            "session, try",
            LockStatement::acquire(key, LockScope::Session, LockWait::Try),
        ),
        ("release", LockStatement::release(key)),
    ]
}

fn cases(dialect: &dyn Dialect) -> String {
    let mut out = String::new();

    for (name, statement) in statements() {
        let rendered = render(&Statement::Lock(statement), dialect).expect("rendered");
        let _ = writeln!(out, "-- {name}\n{}", rendered.sql);

        for (i, param) in rendered.params.iter().enumerate() {
            let _ = writeln!(out, "  {} = {param:?}", i + 1);
        }
    }

    out
}

#[test]
fn postgres() {
    insta::assert_snapshot!(cases(&Postgres));
}

#[test]
fn mysql() {
    insta::assert_snapshot!(cases(&MySql));
}

#[test]
fn sqlite_refuses_advisory_locks() {
    for (name, statement) in statements() {
        assert_eq!(
            render(&Statement::Lock(statement), &Sqlite).map(|r| r.sql),
            Err(RenderError::UnsupportedCapability(
                Capability::AdvisoryLocks
            )),
            "{name}"
        );
    }
}

#[test]
fn lock_statements_bypass_the_cache_and_bind_each_key() {
    let first = Statement::Lock(LockStatement::release(STACK.key(1)));
    let second = Statement::Lock(LockStatement::release(STACK.key(2)));

    let first = render_cached(&first, &Postgres).expect("rendered");
    let second = render_cached(&second, &Postgres).expect("rendered");

    assert_eq!(first.sql, second.sql);
    assert_ne!(first.params, second.params);
}
