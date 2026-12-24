//! A planned table with enum columns.

use rupa::core::ScalarColumn as _;
use rupa::migrate::schema::{Check, ColumnDef, ColumnDefault, Index, Table};
use rupa::migrate::{Engine, Plan};
use rupa::prelude::*;

/// The PostgreSQL type of [`TaskState`], which a plan creates with a native
/// step.
const CREATE_TASK_STATE: &str =
    r#"CREATE TYPE "Task State" AS ENUM ('new', 'in-progress', 'it''s "done"')"#;

/// The state of a task: a named type whose labels need quoting.
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq)]
#[enum_value(name = "Task State", rename_all = "kebab-case")]
pub enum TaskState {
    New,
    InProgress,
    #[enum_value(rename = "it's \"done\"")]
    Done,
}

/// The effort of a task, without a PostgreSQL type, with two labels that
/// differ only in case.
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq)]
pub enum Effort {
    Low,
    High,
    #[enum_value(rename = "HIGH")]
    Urgent,
}

/// A task with a required, a defaulted and a nullable enum.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "tasks", insert)]
pub struct Task {
    #[id]
    pub id: i64,
    pub state: TaskState,
    pub effort: Effort,
    pub previous: Option<TaskState>,
}

/// Creates the PostgreSQL type of [`TaskState`].
pub fn create_task_state() -> Plan {
    Plan::new().native(Engine::Postgres, CREATE_TASK_STATE)
}

/// Creates the table of [`Task`], with defaults, an index on its state and a
/// check that no task of low effort is in progress.
pub fn create_tasks() -> Plan {
    let state = TaskState::InProgress.to_value();
    let effort = Effort::High.to_value();
    let high_or_open = Task::EFFORT
        .eq(Effort::High)
        .or(Task::STATE.ne(TaskState::InProgress));

    Plan::new()
        .create_table(
            Table::of::<Task>()
                .column(
                    ColumnDef::new("state", TaskState::COLUMN_TYPE)
                        .default(ColumnDefault::Value(state)),
                )
                .column(
                    ColumnDef::new("effort", Effort::COLUMN_TYPE)
                        .default(ColumnDefault::Value(effort)),
                )
                .check(Check::on::<Task>("tasks_high_or_open", high_or_open)),
        )
        .create_index(Index::on("tasks_state", Task::STATE))
}
