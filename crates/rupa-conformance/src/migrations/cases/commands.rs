use rupa::DialectId;
use rupa::migrate::commands::{Command, Exit, Format, Redactor, Report};
use rupa::migrate::{Adoption, ApplyOptions, Engine, Recovery, RecoveryAction, RevertTarget};

use super::support::{ALLOW_LATE, dialect, history, script, snapshot_of, undoable, version};
use super::{Harness, catalog, operate, unreachable};
use crate::migrations::fixture::Body;

/// `1` and `2`, each creating a table its down body drops.
fn pair<H: Harness>() -> [Body; 2] {
    [
        undoable::<H>("1", "CREATE TABLE c1 (id INTEGER);", "DROP TABLE c1;"),
        undoable::<H>("2", "CREATE TABLE c2 (id INTEGER);", "DROP TABLE c2;"),
    ]
}

/// The journal rows of every kind.
fn journal<H: Harness>(h: &H) -> i64 {
    h.count("SELECT count(*) FROM _rupa_migrations")
}

pub(super) fn case_inspection_commands_never_write_or_run_bodies<H: Harness>(h: &mut H) {
    let entries = pair::<H>();
    let pair = catalog(&entries);
    let reads = [
        Command::Status,
        Command::Plan(ApplyOptions::DEFAULT),
        Command::RevertPlan(RevertTarget::Last(1)),
    ];

    for command in &reads {
        let outcome = operate(h, &pair, command);

        assert!(outcome.failure.is_none(), "{outcome:?}");
        assert!(
            !h.table_exists("_rupa_migrations") && !h.table_exists("c1"),
            "{} on a fresh target creates nothing",
            command.name()
        );
    }

    let applied = operate(h, &pair, &Command::Apply(ApplyOptions::DEFAULT));
    let rows = journal(h);

    assert_eq!(applied.exit(), Exit::Success, "{applied:?}");

    for command in &reads {
        let outcome = operate(h, &pair, command);

        assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
        assert_eq!(journal(h), rows, "{} writes nothing", command.name());
    }

    assert!(h.table_exists("c2"), "the revert preview ran no down body");
}

pub(super) fn case_commands_apply_and_revert_through_the_library_engine<H: Harness>(h: &mut H) {
    let entries = pair::<H>();
    let pair = catalog(&entries);
    let first = [entries[0]];
    let first = catalog(&first);

    let applied = operate(h, &first, &Command::Apply(ApplyOptions::DEFAULT));
    let late = operate(h, &pair, &Command::Plan(ApplyOptions::DEFAULT));
    let rest = operate(h, &pair, &Command::Apply(ApplyOptions::DEFAULT));
    let reverted = operate(h, &pair, &Command::Revert(RevertTarget::Last(1)));
    let json: serde_json::Value =
        serde_json::from_str(&reverted.render(Format::Json, &Redactor::new())).expect("JSON");

    assert!(
        matches!(&applied.report, Some(Report::Applied(report)) if report.applied == [version("1")]),
        "{applied:?}"
    );
    assert!(
        matches!(&late.report, Some(Report::Plan(plan)) if plan.steps.len() == 1),
        "{late:?}"
    );
    assert_eq!(rest.exit(), Exit::Success);
    assert!(
        matches!(&reverted.report, Some(Report::Reverted(report)) if report.reverted == [version("2")]),
        "{reverted:?}"
    );
    assert_eq!(json["exit"]["code"], 0);
    assert_eq!(json["report"]["remaining"], serde_json::json!(["1"]));
    assert_eq!(history(h), ["1"]);
    assert!(h.table_exists("c1") && !h.table_exists("c2"));

    let blocked = operate(h, &pair, &Command::Revert(RevertTarget::Last(2)));

    assert_eq!(blocked.exit(), Exit::Blocked, "{blocked:?}");
    assert_eq!(history(h), ["1"], "a refused revert undoes nothing");
}

pub(super) fn case_assertion_commands_keep_their_audit_and_refuse_without_writing<H: Harness>(
    h: &mut H,
) {
    let entries = [script::<H>("1", "CREATE TABLE legacy (id INTEGER);")];
    let legacy = catalog(&entries);
    let adoption = Adoption::new(version("1"), "restored from backup").with_evidence("TICKET-7");
    let unknown = Recovery::new(RecoveryAction::Completed(9_999), "the body finished");

    h.execute("CREATE TABLE legacy (id INTEGER)");

    let unmanaged = operate(h, &legacy, &Command::Apply(ApplyOptions::DEFAULT));
    let adopted = operate(h, &legacy, &Command::Adopt(adoption));
    let rows = journal(h);
    let again = operate(h, &legacy, &Command::Adopt(adoption));
    let recovered = operate(h, &legacy, &Command::Recover(unknown));
    let human = adopted.render(Format::Human, &Redactor::new());

    assert_eq!(unmanaged.exit(), Exit::Blocked, "{unmanaged:?}");
    assert_eq!(adopted.exit(), Exit::Success, "{adopted:?}");
    assert!(human.contains("nothing verified it"), "{human}");
    assert_eq!(
        again.exit(),
        Exit::Blocked,
        "a managed target is never adopted again"
    );
    assert_eq!(recovered.exit(), Exit::Blocked, "{recovered:?}");
    assert_eq!(journal(h), rows, "refused assertions record nothing");
    assert_eq!(
        h.count(
            "SELECT count(*) FROM _rupa_migrations WHERE kind = 'adopt' AND reason = 'restored from backup' AND evidence = 'TICKET-7'"
        ),
        1,
        "the adoption is audited"
    );
}

/// `outcome` rendered for people and as its JSON document.
fn rendered(outcome: &rupa::migrate::commands::Outcome<'_>) -> (String, serde_json::Value) {
    let human = outcome.render(Format::Human, &Redactor::new());
    let json = serde_json::from_str(&outcome.render(Format::Json, &Redactor::new())).expect("JSON");

    (human, json)
}

/// The installed lines of a human status report, without their ranks and
/// checksums, which differ between engines.
fn installed(human: &str) -> Vec<(&str, &str)> {
    human
        .lines()
        .filter_map(|line| line.trim_start().strip_prefix('#'))
        .filter_map(|line| {
            let mut fields = line.split(' ').skip(1);

            Some((fields.next()?, fields.next()?))
        })
        .collect()
}

pub(super) fn case_reports_show_the_actual_order_and_the_coverage<H: Harness>(h: &mut H) {
    let entries = [
        script::<H>("1", "CREATE TABLE r1 (id INTEGER);"),
        script::<H>("2", "CREATE TABLE r2 (id INTEGER);"),
        script::<H>("3", "CREATE TABLE r3 (id INTEGER);"),
        snapshot_of::<H>(
            "2",
            "CREATE TABLE r1 (id INTEGER); CREATE TABLE r2 (id INTEGER);",
        ),
    ];
    let incrementals = catalog(&entries[..3]);
    let without_two = [entries[0], entries[2]];
    let with_snapshot = catalog(&entries);

    operate(
        h,
        &catalog(&without_two),
        &Command::Apply(ApplyOptions::DEFAULT),
    );

    let strict = operate(h, &incrementals, &Command::Apply(ApplyOptions::DEFAULT));
    let late = operate(h, &incrementals, &Command::Apply(ALLOW_LATE));
    let status = operate(h, &incrementals, &Command::Status);
    let (strict_human, strict_json) = rendered(&strict);
    let (late_human, late_json) = rendered(&late);
    let (status_human, status_json) = rendered(&status);

    assert_eq!(strict.exit(), Exit::Blocked, "{strict_human}");
    assert!(
        strict_human.contains("2 is pending below an installed version (late)"),
        "{strict_human}"
    );
    assert_eq!(strict_json["failure"]["blockers"][0]["kind"], "late");
    assert_eq!(late.exit(), Exit::Success, "{late_human}");
    assert!(
        late_human.contains("  applied: 2\n  ran late, by permission: 2\n"),
        "{late_human}"
    );
    assert_eq!(late_json["report"]["late"], serde_json::json!(["2"]));
    assert_eq!(
        installed(&status_human),
        [("1", "executed"), ("3", "executed"), ("2", "executed")],
        "{status_human}"
    );
    assert_eq!(
        status_json["report"]["history"]
            .as_array()
            .map(|entries| entries
                .iter()
                .map(|entry| entry["version"].as_str())
                .collect::<Vec<_>>()),
        Some(vec![Some("1"), Some("3"), Some("2")]),
        "history lists the actual installation order"
    );

    h.reset();

    let initialized = operate(h, &with_snapshot, &Command::Apply(ApplyOptions::DEFAULT));
    let covered = operate(h, &with_snapshot, &Command::Status);
    let (initialized_human, initialized_json) = rendered(&initialized);
    let (covered_human, covered_json) = rendered(&covered);

    assert_eq!(initialized.exit(), Exit::Success, "{initialized_human}");
    assert!(
        initialized_human.contains(
            "  initialized from snapshot 2\n  covered by the snapshot, not run: 1, 2\n  applied: 3\n"
        ),
        "{initialized_human}"
    );
    assert_eq!(initialized_json["report"]["snapshot"], "2");
    assert_eq!(
        initialized_json["report"]["covered"],
        serde_json::json!(["1", "2"])
    );
    assert!(
        covered_human.contains("  covered by snapshot 2 (#")
            && covered_human.contains(", executed): 1, 2\n"),
        "{covered_human}"
    );
    assert_eq!(
        covered_json["report"]["coverage"]["source"]["kind"],
        "snapshot"
    );
    assert_eq!(
        covered_json["report"]["coverage"]["source"]["provenance"],
        "executed"
    );
}

pub(super) fn case_offline_commands_never_connect<H: Harness>(h: &mut H) {
    let entries = pair::<H>();
    let pair = catalog(&entries);
    let engine = match dialect(h) {
        DialectId::Postgres => Engine::Postgres,
        DialectId::MySql => Engine::MySql,
        _ => Engine::Sqlite,
    };

    let validated = unreachable::<H, _>(&pair, &Command::Validate(Some(engine)));
    let status = unreachable::<H, _>(&pair, &Command::Status);

    assert_eq!(validated.exit(), Exit::Success, "{validated:?}");
    assert_eq!(status.exit(), Exit::Failed);
    assert!(
        status
            .failure
            .as_ref()
            .is_some_and(|failure| failure.message == "connection refused"),
        "{status:?}"
    );
}
