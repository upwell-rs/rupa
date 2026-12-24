//! The connections, migration runs, migrations and schema changes a captured
//! run reported.

use tracing::Level;

use super::capture::{Log, Seen};

const CONNECTION: &str = "rupa::connection";
const MIGRATION: &str = "rupa::migration";

/// The fields a span and its event both carry, where they have them.
const SHARED: [&str; 9] = [
    "db.system.name",
    "stream",
    "command",
    "version",
    "direction",
    "kind",
    "outcome",
    "error.type",
    "failed_step",
];

/// One connection, migration run, migration or schema change: its span and
/// the event inside it.
#[derive(Debug)]
pub(super) struct Work {
    /// What was done: `connect`, `run apply`, `apply 1`, `create_table`.
    pub(super) what: String,
    pub(super) outcome: String,
    pub(super) error: Option<String>,
    pub(super) stream: Option<String>,
    /// What the span it was made in did.
    pub(super) within: Option<String>,
}

/// Reads the work `log` holds, checking that each piece has one span and one
/// event inside it, which agree, at the level its end asks for.
pub(super) fn work(log: &Log) -> Vec<Work> {
    let is_work = |seen: &Seen| [CONNECTION, MIGRATION].contains(&seen.target.as_str());
    let work: Vec<_> = log
        .spans
        .iter()
        .enumerate()
        .filter(|(_, span)| is_work(span))
        .map(|(index, span)| {
            let inside: Vec<_> = log
                .events
                .iter()
                .filter(|event| event.parent == Some(index) && is_work(event))
                .collect();

            assert_eq!(inside.len(), 1, "one event per piece of work: {span:?}");

            let event = inside[0];

            assert_eq!(span.target, event.target);
            assert!(event.field("elapsed_seconds").is_some(), "{event:?}");

            for name in SHARED {
                assert_eq!(span.field(name), event.field(name), "{name}");
            }

            let outcome = event.field("outcome").expect("an outcome");
            let interrupted = outcome == "cancelled" && span.name.starts_with("migration");
            let level = match outcome {
                "failed" => Level::WARN,
                _ if interrupted => Level::WARN,
                _ => Level::DEBUG,
            };

            assert_eq!(event.level, level, "{event:?}");

            Work {
                what: what(span),
                outcome: outcome.to_owned(),
                error: event.field("error.type").map(str::to_owned),
                stream: event.field("stream").map(str::to_owned),
                within: span.parent.map(|parent| what(&log.spans[parent])),
            }
        })
        .collect();
    let events = log.events.iter().filter(|event| is_work(event)).count();

    assert_eq!(events, work.len(), "an event outside its span: {log:?}");

    work
}

/// What the work of `span` does, or the name of another kind of span.
fn what(span: &Seen) -> String {
    let field = |name| span.field(name).expect("a field of the span");

    match span.name {
        "migration_run" => format!("run {}", field("command")),
        "migration" => format!("{} {}", field("direction"), field("version")),
        "schema_change" => field("kind").to_owned(),
        name => name.to_owned(),
    }
}
