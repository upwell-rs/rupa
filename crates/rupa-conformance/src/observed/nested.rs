//! The cases of writes of a row with nested rows, written once and emitted for
//! both modes.

use rupa::Dialect;
use rupa::core::Capability;
use rupa::prelude::*;
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{captured_async, captured_sync};
use crate::nested_fixture::{Consignment, PackedConsignment};

/// A value of the parent row, which nothing reported may hold.
const LABEL: &str = "observed-nested-label";
/// A value of a nested row, which nothing reported may hold.
const ITEM: &str = "observed-nested-item";

macro_rules! nested_cases {
    ($mode:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The cases of one mode.
        pub mod $mode {
            use super::*;
            use rupa::$mode::Transactional;

            /// A write with nested rows is one transaction, in which the
            /// statement of each table is observed with its text and without
            /// its values. A database without `RETURNING` reads the new key
            /// back with a statement of its own.
            pub $($async)* fn a_write_of_nested_rows<E: Transactional>(e: &E) {
                let capture = Capture::new(Level::TRACE);
                let packed = PackedConsignment::new(LABEL, &[ITEM]);

                $captured!(capture, {
                    insert::<Consignment>()
                        .values(&packed)
                        .execute(e)
                        $($await)*
                        .expect("inserts");
                });

                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .in_a_transaction()
                    .hiding(&[LABEL, ITEM]);

                let expected: &[_] = match e.dialect().supports(Capability::Returning) {
                    true => &[("insert", "consignments"), ("insert", "consignment_items")],
                    false => &[
                        ("insert", "consignments"),
                        ("select", "consignments"),
                        ("insert", "consignment_items"),
                    ],
                };

                assert_eq!(reported.operations().len(), expected.len(), "{reported:?}");

                for (statement, (operation, table)) in reported.statements.iter().zip(expected) {
                    assert_eq!(statement.operation.as_deref(), Some(*operation));
                    assert!(statement.names(table), "{statement:?}");
                }

                assert_eq!(reported.transactions, ["committed"]);
            }

            /// A write whose parent row is missing is a transaction rolled
            /// back.
            pub $($async)* fn a_write_of_nested_rows_undone<E: Transactional>(e: &E) {
                let capture = Capture::new(Level::TRACE);
                let missing = PackedConsignment {
                    id: Some(-1),
                    ..PackedConsignment::new(LABEL, &[ITEM])
                };

                let written = $captured!(capture, {
                    update::<Consignment>().values(&missing).execute(e)$($await)*
                });
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .in_a_transaction()
                    .hiding(&[LABEL, ITEM]);

                assert!(written.is_err());
                assert_eq!(reported.operations().first(), Some(&"update"));
                assert_eq!(reported.transactions, ["rolled_back"]);
            }
        }
    };
}

nested_cases!(sync, captured_sync, [], []);
nested_cases!(asynchronous, captured_async, [async], [.await]);
