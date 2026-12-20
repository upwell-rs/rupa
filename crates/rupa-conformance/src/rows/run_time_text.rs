//! The run-time text cases: a table whose name is only known at run time and
//! holds both quote characters, made, written and read with
//! `raw().ident(..)`, `sql_unchecked(..)` and bound values, buffered and
//! streamed (inside a transaction too, where PostgreSQL reads through a
//! server-side cursor). Written once and emitted for both modes like the
//! other `rows_*` cases; the memory backend refuses raw SQL, so these run on
//! the SQL drivers only.

use rupa::fetch::Stream;
use rupa::{Query, raw};

use super::TWO;

const LABELS: [&str; 4] = ["one", "two", "three", "four"];

/// A name holding the quote character of every dialect.
fn table() -> String {
    format!("run{}time`text", '"')
}

/// The labels of ids above one, but the third, in id order: the numbers of
/// the two bound values depend on the text between them.
fn selected(table: String) -> Query<Vec<String>> {
    raw()
        .sql("SELECT label FROM ")
        .ident(table)
        .sql(" WHERE id > ")
        .bind(1_i64)
        .sql_unchecked(" AND label <> ")
        .bind("three".to_owned())
        .sql(" ORDER BY id")
        .rows::<Vec<String>>()
}

fn streamed(table: String) -> Query<impl Iterator<Item = String> + Stream<Item = String>> {
    selected(table).streamed()
}

fn in_twos(table: String) -> Query<impl Iterator<Item = Vec<String>> + Stream<Item = Vec<String>>> {
    selected(table).batches(TWO)
}

fn expected() -> Vec<String> {
    vec!["two".to_owned(), "four".to_owned()]
}

fn create(table: String) -> Query<u64> {
    raw()
        .sql("CREATE TABLE ")
        .ident(table)
        .sql_unchecked(" (id BIGINT PRIMARY KEY, label VARCHAR(40) NOT NULL)")
        .affected()
}

fn put(table: String, id: i64, label: &str) -> Query<u64> {
    raw()
        .sql("INSERT INTO ")
        .ident(table)
        .sql_unchecked(" (id, label) VALUES (")
        .bind(id)
        .sql_unchecked(", ")
        .bind(label.to_owned())
        .sql(")")
        .affected()
}

fn drop_table(table: String) -> Query<u64> {
    raw().sql("DROP TABLE ").ident(table).affected()
}

macro_rules! run_time_text_cases {
    ($mode:ident, $read:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The run-time text cases of one mode.
        pub mod $mode {
            use super::{LABELS, create, drop_table, expected, in_twos, put, selected, streamed, table};
            use crate::rows::ok;
            use rupa::Execute as _;
            use crate::rows::$read::collect;
            use rupa::$mode::{Executor, Portal, Transaction, Transactional};

            $($async)* fn setup<E: Executor>(e: &E) {
                create(table()).execute(e)$($await)*.expect("create the table");

                for (id, label) in (1_i64..).zip(LABELS) {
                    let written = put(table(), id, label).execute(e)$($await)*.expect("insert");

                    assert_eq!(written, 1);
                }
            }

            $($async)* fn teardown<E: Executor>(e: &E) {
                drop_table(table()).execute(e)$($await)*.expect("drop the table");
            }

            /// A table named at run time, with both quote characters in its
            /// name, reads buffered and streamed, by row and in batches.
            pub $($async)* fn rows_of_run_time_text<E: Portal>(e: &E) {
                setup(e)$($await)*;

                let buffered = selected(table()).execute(e)$($await)*.expect("buffered");
                let rows = ok(collect(streamed(table()).execute(&e))$($await)*);
                let batches = ok(collect(in_twos(table()).execute(&e))$($await)*);

                assert_eq!(buffered, expected());
                assert_eq!(rows, expected());
                assert_eq!(batches, [expected()]);
                teardown(e)$($await)*;
            }

            /// The same table, written and read inside a transaction: its
            /// rows and batches stream through whatever the driver opens
            /// there (a server-side cursor on PostgreSQL), and see the write
            /// made in it.
            pub $($async)* fn rows_of_run_time_text_in_a_transaction<'e, E>(e: &'e E)
            where
                E: Portal + Transactional,
                E::Tx<'e>: Portal,
            {
                setup(e)$($await)*;

                let tx = e.begin()$($await)*.expect("begin");

                put(table(), 5, "five").execute(&tx)$($await)*.expect("insert in the transaction");

                let rows = ok(collect(streamed(table()).execute(&tx))$($await)*);
                let batches = ok(collect(in_twos(table()).execute(&tx))$($await)*);
                let buffered = selected(table()).execute(&tx)$($await)*.expect("buffered");
                let mut all = expected();

                all.push("five".to_owned());
                assert_eq!(rows, all);
                assert_eq!(buffered, all);
                assert_eq!(batches, [expected(), vec!["five".to_owned()]]);
                tx.commit()$($await)*.expect("commit");
                teardown(e)$($await)*;
            }
        }
    };
}

run_time_text_cases!(sync, iterate, [], []);
run_time_text_cases!(asynchronous, poll, [async], [.await]);
