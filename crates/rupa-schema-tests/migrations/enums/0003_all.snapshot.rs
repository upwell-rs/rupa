//! The tickets and tasks as the migrations before leave them.

use rupa::EnumValue as _;
use rupa::core::custom::CustomType;
use rupa::migrate::{Plan, PlannedMigration};

use crate::{LATER_PRIORITY, Status};

/// A snapshot that lists the labels of `priority` in their order, which is
/// not the order they were added in.
#[derive(Debug)]
pub struct All;

impl PlannedMigration for All {
    fn plan(&self) -> Plan {
        static SEEN: CustomType = CustomType::set(&LATER_PRIORITY);

        Plan::new()
            .create_type(Status::TYPE)
            .create_type(&LATER_PRIORITY)
            .create_table(crate::tickets())
            .create_table(crate::tasks(&SEEN))
    }
}
