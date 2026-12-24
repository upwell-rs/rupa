//! Create the tasks, with a set of an enum that says nothing of its bits.

use rupa::core::custom::CustomType;
use rupa::migrate::{Plan, PlannedMigration};

use crate::PRIORITY;

/// A planned migration whose enum is written by hand.
#[derive(Debug)]
pub struct CreateTasks;

impl PlannedMigration for CreateTasks {
    fn plan(&self) -> Plan {
        static SEEN: CustomType = CustomType::set(&PRIORITY);

        Plan::new()
            .create_type(&PRIORITY)
            .create_table(crate::tasks(&SEEN))
    }
}
