//! The records of transactions and savepoints.

use super::capture::logged_during;
use super::expected::{ELAPSED, logged};
use crate::dialect::DialectId;
use crate::exec::ExecError;
use crate::observe::event::{Event, TransactionEnd, TransactionStep};
use crate::observe::records::Records;
use crate::observe::signals::emit;
use crate::observe::test_support::Refused;

#[test]
fn a_transaction_is_one_record_and_a_warning_only_if_a_step_failed() {
    let failed = TransactionEnd::Failed {
        step: TransactionStep::Commit,
        kind: Refused.kind(),
    };
    let cases = [
        (
            (1, TransactionEnd::RolledBack),
            log::Level::Debug,
            concat!(
                "savepoint 1 on sqlite rolled_back after 1.5s",
                r#" db.system.name="sqlite" depth=1 outcome="rolled_back" elapsed_seconds=1.5"#,
            ),
        ),
        (
            (0, failed),
            log::Level::Warn,
            concat!(
                "transaction on sqlite failed to commit after 1.5s (Constraint(Unique))",
                r#" db.system.name="sqlite" depth=0 outcome="failed" failed_step="commit""#,
                " error.type=Constraint(Unique) elapsed_seconds=1.5",
            ),
        ),
    ];

    for ((depth, end), level, text) in cases {
        let event = Event::Transaction {
            dialect: DialectId::Sqlite,
            depth,
            end,
            elapsed: ELAPSED,
        };
        let records = logged_during(|| emit::<Records>(&event));

        assert_eq!(
            records,
            [logged(level, "rupa::transaction", text.to_owned())]
        );
    }
}
