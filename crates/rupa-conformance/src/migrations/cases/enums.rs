use rupa::migrate::Planned;
use rupa::prelude::*;
use rupa::{DialectId, insert, select};

use super::support::{dialect, planned};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{
    Effort, Plans, Task, TaskState, create_task_state_and_tasks, create_tasks,
};

/// Enum columns, their defaults, an index and a check over them apply on every
/// dialect, and the entity they are planned from reads and writes them. On
/// PostgreSQL the plan creates the named type first.
pub(super) fn case_enum_columns_apply_and_round_trip_on_every_dialect<H: Harness>(h: &mut H) {
    let plan = match dialect(h) {
        DialectId::Postgres => create_task_state_and_tasks,
        _ => create_tasks,
    };
    let entries = [Planned(Plans(planned::<H>("1"), plan))];
    let defaulted = Task {
        id: 1,
        state: TaskState::InProgress,
        effort: Effort::High,
        previous: None,
    };
    let written = Task {
        id: 2,
        state: TaskState::Done,
        effort: Effort::High,
        previous: Some(TaskState::New),
    };
    let refused = Task {
        id: 3,
        state: TaskState::InProgress,
        effort: Effort::Low,
        previous: None,
    };

    wait!(h, h.connect().apply(&catalog(&entries))).expect("enum columns apply");
    h.execute("INSERT INTO tasks (id) VALUES (1)");

    let session = h.connect();

    wait!(
        h,
        insert::<Task>()
            .value(&written)
            .affected()
            .execute(&session)
    )
    .expect("enum labels bind");
    wait!(
        h,
        insert::<Task>()
            .value(&refused)
            .affected()
            .execute(&session)
    )
    .expect_err("the check compares both enums");

    let tasks = wait!(
        h,
        select::<Task>()
            .order_by(Task::ID.asc())
            .all()
            .execute(&session)
    )
    .expect("enum labels decode");

    assert_eq!(tasks, [defaulted, written]);
}
