//! Add a priority before the others, which keep their bits.

use rupa::migrate::schema::{TypeChange, TypeRef, ValuePosition};
use rupa::migrate::{Plan, PlannedMigration};

/// A planned migration whose label has the next bit, not the first.
#[derive(Debug)]
pub struct AddUrgent;

impl PlannedMigration for AddUrgent {
    fn plan(&self) -> Plan {
        Plan::new().alter_type(
            TypeRef::named("priority"),
            TypeChange::AddValue {
                value: "urgent",
                position: ValuePosition::Before("low"),
            },
        )
    }
}
