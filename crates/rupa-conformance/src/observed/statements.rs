//! The cases of single statements run on an executor, written once and
//! emitted for both modes.

use rupa::core::ValueRef;
use rupa::core::prepared::{Placeholder, StaticQuery};
use rupa::prelude::*;
use rupa::{Dialect, Query, raw};
use tracing::Level;

use super::capture::Capture;
use super::reported::Reported;
use super::{NOTHING, captured_async, captured_sync, note};
use crate::fixture::{NewSetting, Note, SetPinned, Setting};

/// A value bound by the plain statements, which nothing reported may hold.
const PLAIN_VALUE: &str = "observed-plain-value";
/// A value bound by a statement built once.
const BOUND_VALUE: &str = "observed-bound-value";
/// Run-time SQL text, which nothing reported may hold.
const RUN_TIME_TEXT: &str = "observed-run-time-text";
/// The values of the unique key a second insert is refused for, which
/// databases quote in their messages.
const TAKEN: [&str; 2] = ["observed-taken-stack", "observed-taken-key"];

fn titled() -> Query<Vec<Note>> {
    select::<Note>()
        .filter(Note::TITLE.eq(Placeholder::<&str>::new(0)))
        .all()
}

fn named() -> Query<Vec<i64>> {
    raw()
        .sql("SELECT id FROM conformance.")
        .ident("notes")
        .rows::<Vec<i64>>()
}

fn unchecked() -> Query<Vec<i64>> {
    raw()
        .sql("SELECT id FROM conformance.notes WHERE title = ")
        .sql_unchecked(format!("'{RUN_TIME_TEXT}'"))
        .rows::<Vec<i64>>()
}

static TITLED: StaticQuery<Vec<Note>> = StaticQuery::new(titled);
static NAMED: StaticQuery<Vec<i64>> = StaticQuery::new(named);
static UNCHECKED: StaticQuery<Vec<i64>> = StaticQuery::new(unchecked);

macro_rules! statement_cases {
    ($mode:ident, $captured:ident, [$($async:tt)*], [$($await:tt)*]) => {
        /// The cases of one mode.
        pub mod $mode {
            use super::*;
            use rupa::$mode::Executor;

            /// Each kind of typed statement, and a raw one of fixed text,
            /// is observed once with its text and without its values.
            pub $($async)* fn plain_statements<E: Executor>(e: &E) {
                let capture = Capture::new(Level::TRACE);

                $captured!(capture, {
                    insert::<Note>()
                        .values(&note(PLAIN_VALUE))
                        .affected()
                        .execute(e)
                        $($await)*
                        .expect("insert");
                    select::<Note>()
                        .filter(Note::TITLE.eq(PLAIN_VALUE))
                        .all()
                        .execute(e)
                        $($await)*
                        .expect("select");
                    update::<Note>()
                        .apply(&SetPinned { pinned: Some(true) })
                        .filter(Note::TITLE.eq(PLAIN_VALUE))
                        .affected()
                        .execute(e)
                        $($await)*
                        .expect("update");
                    delete::<Note>()
                        .filter(Note::TITLE.eq(PLAIN_VALUE))
                        .affected()
                        .execute(e)
                        $($await)*
                        .expect("delete");
                    raw()
                        .sql(NOTHING)
                        .rows::<Vec<i64>>()
                        .execute(e)
                        $($await)*
                        .expect("raw");
                });

                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .hiding(&[PLAIN_VALUE]);

                assert_eq!(
                    reported.operations(),
                    ["insert", "select", "update", "delete", "raw"]
                );
                assert_eq!(reported.statements[4].sql.as_deref(), Some(NOTHING));
                assert!(
                    reported.statements[..4].iter().all(|statement| statement.names("notes")),
                    "{reported:?}"
                );
            }

            /// Asking whether rows exist or how many there are is not a
            /// `select`.
            pub $($async)* fn questions_about_rows<E: Executor>(e: &E) {
                let capture = Capture::new(Level::TRACE);

                $captured!(capture, {
                    select::<Note>().exists().execute(e)$($await)*.expect("exists");
                    select::<Note>().count().execute(e)$($await)*.expect("count");
                });

                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .with_text_naming("notes");

                assert_eq!(reported.operations(), ["exists", "count"]);
            }

            /// A statement built once is observed once per call, with its
            /// text and without the values of the call.
            pub $($async)* fn a_bound_statement<E: Executor>(e: &E) {
                let capture = Capture::new(Level::TRACE);
                let values = [ValueRef::Text(BOUND_VALUE)];

                $captured!(capture, {
                    e.execute_bound(TITLED.bind(&values), TITLED.query().expect())
                        $($await)*
                        .expect("runs");
                });

                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .with_text_naming("notes")
                    .hiding(&[BOUND_VALUE]);

                assert_eq!(reported.operations(), ["select"]);
            }

            /// A statement holding a run-time name or text reports no text,
            /// run as it is or built once.
            pub $($async)* fn run_time_text<E: Executor>(e: &E) {
                let capture = Capture::new(Level::TRACE);

                $captured!(capture, {
                    named().execute(e)$($await)*.expect("a run-time name");
                    unchecked().execute(e)$($await)*.expect("run-time text");

                    for built in [&NAMED, &UNCHECKED] {
                        e.execute_bound(built.bind(&[]), built.query().expect())
                            $($await)*
                            .expect("runs");
                    }
                });

                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .succeeded()
                    .hiding(&[RUN_TIME_TEXT]);

                assert_eq!(reported.operations(), ["raw"; 4]);
                assert!(
                    reported.statements.iter().all(|statement| statement.sql.is_none()),
                    "{reported:?}"
                );
            }

            /// A unique violation is reported by its kind, without the
            /// database's message or the refused values.
            pub $($async)* fn a_unique_violation<E: Executor>(e: &E) {
                let capture = Capture::new(Level::TRACE);
                let [stack, key] = TAKEN;
                let taken = NewSetting::new(stack, key, PLAIN_VALUE);

                insert::<Setting>()
                    .values(&taken)
                    .affected()
                    .execute(e)
                    $($await)*
                    .expect("a first setting");

                let refused = $captured!(capture, {
                    insert::<Setting>()
                        .values(&taken)
                        .affected()
                        .execute(e)
                        $($await)*
                });
                let reported = Reported::of(&capture)
                    .on(e.dialect().id())
                    .with_text_naming("settings")
                    .hiding(&[stack, key, PLAIN_VALUE]);

                assert!(refused.is_err());
                assert_eq!(reported.operations(), ["insert"]);
                assert_eq!(
                    (
                        reported.statements[0].outcome.as_deref(),
                        reported.statements[0].error.as_deref(),
                        reported.statements[0].level
                    ),
                    (Some("failed"), Some("Constraint(Unique)"), Level::WARN)
                );
            }

            /// A statement over the executor's threshold is a slow one.
            pub $($async)* fn a_slow_statement<E: Executor>(slow: &E) {
                let capture = Capture::new(Level::TRACE);

                $captured!(capture, {
                    raw()
                        .sql(NOTHING)
                        .rows::<Vec<i64>>()
                        .execute(slow)
                        $($await)*
                        .expect("runs");
                });

                let reported = Reported::of(&capture).on(slow.dialect().id());

                assert_eq!(reported.operations(), ["raw"]);
                assert_eq!(
                    (
                        reported.statements[0].slow,
                        reported.statements[0].level,
                        reported.statements[0].outcome.as_deref()
                    ),
                    (true, Level::WARN, Some("succeeded"))
                );
            }
        }
    };
}

statement_cases!(sync, captured_sync, [], []);
statement_cases!(asynchronous, captured_async, [async], [.await]);
