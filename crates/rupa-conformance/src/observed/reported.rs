//! What a captured run reported: rupa's spans and events, the statement ones
//! paired into observations. Those of other crates (`sqlx::query`, for one)
//! are left out.

use rupa::core::DialectId;
use tracing::Level;

use super::capture::{Capture, Log, Seen};
use super::work::{Work, work};

const STATEMENT: &str = "rupa::statement";
const TRANSACTION: &str = "rupa::transaction";
const FETCH: &str = "rupa::fetch";
const POOL: &str = "rupa::pool";

/// The fields a statement's span and its event both carry.
const SHARED: [&str; 5] = [
    "db.system.name",
    "db.operation.name",
    "db.query.text",
    "outcome",
    "error.type",
];

/// One observation of a statement: its span and the event inside it.
#[derive(Debug)]
pub(super) struct Observation {
    system: Option<String>,
    pub(super) operation: Option<String>,
    pub(super) sql: Option<String>,
    pub(super) outcome: Option<String>,
    pub(super) error: Option<String>,
    pub(super) slow: bool,
    pub(super) level: Level,
    /// The name of the span the statement's span was made in.
    pub(super) within: Option<&'static str>,
}

impl Observation {
    /// Whether a text is reported and names `table`.
    pub(super) fn names(&self, table: &str) -> bool {
        self.sql.as_deref().is_some_and(|sql| sql.contains(table))
    }
}

/// A failure reported by an event of its own: of a transaction's step, of
/// reading more rows of a stream, or of waiting for a pool's connection.
#[derive(Debug, PartialEq, Eq)]
pub(super) struct Failure {
    /// The step or the operation that failed, or the database of the pool.
    pub(super) what: Option<String>,
    pub(super) error: Option<String>,
    /// The name of the span it was reported in.
    pub(super) within: Option<&'static str>,
}

impl Failure {
    /// The failure `event` reports, named by its field `what`.
    fn of(event: &Seen, what: &str, log: &Log) -> Self {
        assert_eq!(event.level, Level::WARN, "{event:?}");
        assert!(event.field("error.type").is_some(), "{event:?}");

        Self {
            what: event.field(what).map(str::to_owned),
            error: event.field("error.type").map(str::to_owned),
            within: event.parent.map(|parent| log.spans[parent].name),
        }
    }
}

/// Everything rupa reported during a captured run.
#[derive(Debug)]
pub(super) struct Reported {
    pub(super) statements: Vec<Observation>,
    /// The outcome of each transaction and savepoint, in the order they
    /// ended.
    pub(super) transactions: Vec<String>,
    /// The steps of transactions that failed.
    pub(super) failed_steps: Vec<Failure>,
    /// The streams whose later rows could not be read.
    pub(super) failed_fetches: Vec<Failure>,
    /// The checkouts for which no connection was free in time.
    pub(super) timed_out_checkouts: Vec<Failure>,
    /// The connections, migration runs, migrations and schema changes, in the
    /// order they started.
    pub(super) work: Vec<Work>,
    /// Every span and event with all their fields and messages.
    everything: String,
}

impl Reported {
    /// Reads `capture`, checking that each statement has one span and one
    /// event inside it, which agree.
    pub(super) fn of(capture: &Capture) -> Self {
        let log = capture.log();
        let ours = |seen: &&Seen| seen.target.starts_with("rupa::");
        let events: Vec<&Seen> = log.events.iter().filter(ours).collect();
        let statements: Vec<Observation> = log
            .spans
            .iter()
            .enumerate()
            .filter(|(_, span)| span.target == STATEMENT)
            .map(|(index, span)| {
                let inside: Vec<_> = events
                    .iter()
                    .filter(|event| event.parent == Some(index))
                    .collect();

                assert_eq!(inside.len(), 1, "one event per statement: {span:?}");

                let event = inside[0];

                assert_eq!((span.name, event.target.as_str()), ("statement", STATEMENT));

                for name in SHARED {
                    assert_eq!(span.field(name), event.field(name), "{name}");
                }

                let field = |name| event.field(name).map(str::to_owned);

                Observation {
                    system: field("db.system.name"),
                    operation: field("db.operation.name"),
                    sql: field("db.query.text"),
                    outcome: field("outcome"),
                    error: field("error.type"),
                    slow: event.field("slow") == Some("true"),
                    level: event.level,
                    within: span.parent.map(|parent| log.spans[parent].name),
                }
            })
            .collect();
        let statement_events = events.iter().filter(|e| e.target == STATEMENT).count();
        let transactions = events
            .iter()
            .filter(|event| event.target == TRANSACTION)
            .filter_map(|event| event.field("outcome").map(str::to_owned))
            .collect();

        let failed_steps = events
            .iter()
            .filter(|event| event.field("failed_step").is_some())
            .map(|event| Failure::of(event, "failed_step", &log))
            .collect();
        let failed_fetches = events
            .iter()
            .filter(|event| event.target == FETCH)
            .map(|event| Failure::of(event, "db.operation.name", &log))
            .collect();
        let timed_out_checkouts = events
            .iter()
            .filter(|event| event.target == POOL)
            .map(|event| Failure::of(event, "db.system.name", &log))
            .collect();

        assert!(log.entered.is_empty(), "every span was left");
        assert_eq!(
            statement_events,
            statements.len(),
            "a statement event outside a statement span: {events:?}"
        );

        Self {
            statements,
            transactions,
            failed_steps,
            failed_fetches,
            timed_out_checkouts,
            work: work(&log),
            everything: format!(
                "{:?}{events:?}",
                log.spans.iter().filter(ours).collect::<Vec<_>>()
            ),
        }
    }

    /// The operation of each observation, in the order the statements
    /// started.
    pub(super) fn operations(&self) -> Vec<&str> {
        self.statements
            .iter()
            .filter_map(|statement| statement.operation.as_deref())
            .collect()
    }

    /// Checks that every observation names `dialect`'s database system.
    pub(super) fn on(self, dialect: DialectId) -> Self {
        for statement in &self.statements {
            assert_eq!(statement.system.as_deref(), Some(dialect.as_str()));
        }

        self
    }

    /// Checks that every statement succeeded in time.
    pub(super) fn succeeded(self) -> Self {
        for statement in &self.statements {
            assert_eq!(
                (
                    statement.outcome.as_deref(),
                    statement.error.as_deref(),
                    statement.slow,
                    statement.level
                ),
                (Some("succeeded"), None, false, Level::DEBUG),
                "{statement:?}"
            );
        }

        self
    }

    /// Checks that every statement failed, with the kind of its error.
    pub(super) fn failed(self) -> Self {
        for statement in &self.statements {
            assert_eq!(
                (statement.outcome.as_deref(), statement.level),
                (Some("failed"), Level::WARN),
                "{statement:?}"
            );
            assert!(statement.error.is_some(), "{statement:?}");
        }

        self
    }

    /// Checks that every statement ran inside a transaction's span.
    pub(super) fn in_a_transaction(self) -> Self {
        for statement in &self.statements {
            assert_eq!(statement.within, Some("transaction"), "{statement:?}");
        }

        self
    }

    /// Checks that every statement reports a text naming `table`.
    pub(super) fn with_text_naming(self, table: &str) -> Self {
        for statement in &self.statements {
            assert!(statement.names(table), "{statement:?}");
        }

        self
    }

    /// Checks that none of `secrets` appears in any field or message.
    pub(super) fn hiding(self, secrets: &[&str]) -> Self {
        for secret in secrets {
            assert!(!self.everything.contains(secret), "{secret} appears");
        }

        self
    }
}
