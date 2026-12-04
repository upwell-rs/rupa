//! Statements prepared once for many calls: their SQL is what the statement
//! renders as with a call's values in place, and they bind those values in
//! the same order.

#[path = "../../rupa-core/tests/fixtures/mod.rs"]
mod fixtures;

use fixtures::User;
use rupa_core::dialect::{MySql, Postgres, Sqlite};
use rupa_core::ir::{Binding, Slot, Statement};
use rupa_core::prelude::*;
use rupa_core::prepared::Placeholder;
use rupa_core::{Dialect, Value, ValueRef};
use rupa_sql::{RenderError, prepare, render};

const DIALECTS: [&dyn Dialect; 3] = [&Postgres, &MySql, &Sqlite];

/// Users by email who are active, with the email a slot and `active` a
/// value of the statement, and the email again in an `OR`: a repeated slot.
fn by_email() -> Statement {
    let email = Placeholder::<&str>::new(0);

    select::<User>()
        .filter(
            User::EMAIL
                .eq(email)
                .and(User::ACTIVE.eq(true))
                .or(User::EMAIL.gt(email)),
        )
        .limit(10)
        .all()
        .into_statement()
}

#[test]
fn prepared_sql_is_the_sql_of_the_statement_with_its_values() {
    let statement = by_email();
    let values = [ValueRef::Text("ada@example.com")];
    let with_values = statement.bind_slots(&values).expect("binds");

    for dialect in DIALECTS {
        let prepared = prepare(&statement, dialect).expect("prepares");
        let rendered = render(&with_values, dialect).expect("renders");
        let bound: Vec<Value> = prepared
            .values(&values)
            .expect("every slot has a value")
            .map(|value| value.to_value())
            .collect();

        assert_eq!(prepared.sql().as_ref(), rendered.sql, "{:?}", dialect.id());
        assert_eq!(bound, rendered.params, "{:?}", dialect.id());
    }
}

#[test]
fn slots_bind_the_call_and_values_the_statement() {
    let prepared = prepare(&by_email(), &Postgres).expect("prepares");

    let slots: Vec<_> = prepared
        .bindings()
        .iter()
        .map(|binding| match binding {
            Binding::Slot(slot) => Some(*slot),
            _ => None,
        })
        .collect();

    assert_eq!(slots[0], Some(Slot(0)));
    assert_eq!(slots[1], None);
    assert_eq!(slots[2], Some(Slot(0)));
    assert_eq!(prepared.bindings()[1], Binding::Value(Value::Bool(true)));
}

#[test]
fn rendering_a_statement_with_slots_still_needs_its_values() {
    let error = render(&by_email(), &Sqlite).expect_err("slot 0 has no value");

    assert!(
        matches!(error, RenderError::UnboundSlot(Slot(0))),
        "{error:?}"
    );
}
