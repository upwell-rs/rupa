use rupa::migrate::Planned;
use rupa::prelude::*;
use rupa::{DialectId, insert, select};

use super::planted::assert_no_planted_operator_ran;
use super::support::{dialect, planned};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{Effort, Plans, Task, TaskState, create_task_state, create_tasks};
use crate::planted::Operands;

/// A bare comparison of a named enum, which takes a planted operator.
const BARE: &str = r#"SELECT count(*) FROM tasks WHERE state = 'it''s "done"'"#;

/// Enum columns, their defaults, an index and a check over them apply on every
/// dialect, and the entity they are planned from reads and writes them,
/// labels that differ only in case included. A migration creates
/// the named type first. On PostgreSQL the check takes `pg_catalog`'s
/// operator: one for the type planted on the search path before the table
/// is created is never called.
pub(super) fn case_enum_columns_apply_and_round_trip_on_every_dialect<H: Harness>(h: &mut H) {
    let names = [TaskState::TYPE.name.expect("a named type").quoted()];
    let operands = Operands(&names);
    let postgres = dialect(h) == DialectId::Postgres;
    let entries = [
        Planned(Plans(planned::<H>("1"), create_task_state)),
        Planned(Plans(planned::<H>("2"), create_tasks)),
    ];
    let defaulted = Task {
        id: 1,
        state: TaskState::InProgress,
        effort: Effort::High,
        previous: None,
    };
    let written = [
        Task {
            id: 2,
            state: TaskState::Done,
            effort: Effort::High,
            previous: Some(TaskState::New),
        },
        Task {
            id: 3,
            state: TaskState::Done,
            effort: Effort::Urgent,
            previous: None,
        },
    ];
    let refused = Task {
        id: 4,
        state: TaskState::InProgress,
        effort: Effort::Low,
        previous: None,
    };

    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("the enum type is created");

    if postgres {
        h.execute(&operands.plant());
    }

    wait!(h, h.connect().apply(&catalog(&entries))).expect("enum columns apply");
    h.execute("INSERT INTO tasks (id) VALUES (1)");

    let session = h.connect();

    wait!(
        h,
        insert::<Task>()
            .values(&written)
            .affected()
            .execute(&session)
    )
    .expect("enum labels bind");
    wait!(
        h,
        insert::<Task>()
            .values(&refused)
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

    assert_eq!(tasks[..1], [defaulted]);
    assert_eq!(tasks[1..], written);

    if postgres {
        assert_no_planted_operator_ran(h, BARE);
        assert_eq!(h.count(BARE), 0, "the planted `=` answers false");
    }
}
