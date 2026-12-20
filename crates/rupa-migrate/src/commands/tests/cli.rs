//! Tests of the migrate command line: argument parsing and its mapping to runs.

use std::io;

use clap::Parser as _;

use super::super::cli::Migrate;
use super::*;
use crate::{ApplyOptions, Init, Order, RecoveryAction, RevertTarget};

fn parse(args: &[&str]) -> Migrate {
    Migrate::try_parse_from(["migrate"].iter().chain(args)).expect("valid arguments")
}

#[test]
fn arguments_become_the_typed_commands() {
    let apply = parse(&["apply", "--through", "2", "--allow-late", "--full-replay"]);
    let revert = parse(&["revert", "--to", "1", "--dry-run"]);
    let last = parse(&["revert", "--last", "2"]);
    let recover = parse(&[
        "recover",
        "completed",
        "7",
        "--reason",
        "the index exists",
        "--evidence",
        "psql \\d",
    ]);

    assert!(matches!(
        apply.command(VersionScheme::Numbered),
        Ok(Command::Apply(options)) if options == ApplyOptions::new()
            .order(Order::AllowLate)
            .through(version("2"))
            .init(Init::FullReplay)
    ));
    assert!(matches!(
        revert.command(VersionScheme::Numbered),
        Ok(Command::RevertPlan(RevertTarget::To(to))) if to == version("1")
    ));
    assert!(matches!(
        last.command(VersionScheme::Numbered),
        Ok(Command::Revert(RevertTarget::Last(2)))
    ));
    assert!(matches!(
        recover.command(VersionScheme::Numbered),
        Ok(Command::Recover(recovery)) if recovery.action == RecoveryAction::Completed(7)
            && recovery.reason == "the index exists"
            && recovery.evidence == Some("psql \\d")
    ));
    assert_eq!(revert.operation.name(), "revert-plan");
}

#[test]
fn a_password_with_an_unencoded_slash_never_reaches_the_report() {
    let url = "postgres://app:pa/ss@db/app";
    let migrate = parse(&["status", "--url", url, "--format", "json"]);
    let entries = NUMBERED;
    let numbered = catalog(&entries);
    let mut outcome = Outcome::new("status", &numbered).fail(Failure::new(
        &io::Error::other(format!("connecting to {url}: password pa/ss rejected")),
        Exit::Failed,
    ));

    outcome.target = migrate.url.as_deref().map(redact_url);

    let json = outcome.render(Format::Json, &migrate.redactor());
    let human = outcome.render(Format::Human, &migrate.redactor());

    assert!(!json.contains("pa/ss"), "{json}");
    assert!(!human.contains("pa/ss"), "{human}");
    assert!(json.contains("postgres://app:***@db/app"), "{json}");
}

#[test]
fn assertions_need_a_reason_and_reverts_a_selection() {
    for args in [
        &["adopt", "--through", "2"][..],
        &["recover", "restored", "7"],
        &["revert"],
        &["revert", "--to", "1", "--last", "1"],
        &["create", "notes", "--snapshot", "--down"],
    ] {
        let parsed = Migrate::try_parse_from(["migrate"].iter().chain(args));

        assert!(parsed.is_err(), "{args:?} must be refused");
    }
}

#[test]
fn versions_are_parsed_with_the_catalog_scheme() {
    let adopt = parse(&["adopt", "--through", "0002", "--reason", "legacy"]);

    assert!(
        adopt.command(VersionScheme::Numbered).is_err(),
        "not canonical"
    );
    assert!(adopt.command(VersionScheme::UtcTimestamp).is_err());
}

#[test]
fn the_url_is_masked_and_global() {
    let migrate = parse(&[
        "status",
        "--url",
        "postgres://app:s3cret@db/app",
        "--format",
        "json",
    ]);

    assert_eq!(migrate.format, Format::Json);
    assert_eq!(
        migrate.redactor().redact("postgres://app:s3cret@db/app"),
        "postgres://app:***@db/app"
    );
}
