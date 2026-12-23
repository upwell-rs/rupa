//! Tests of the classification of a target against its catalog.

use super::*;

#[test]
fn a_fresh_target_has_every_entry_pending() {
    let entries = [imperative("2"), planned("1")];
    let catalog = catalog(&entries);

    let status = catalog.classify(
        inspection(Exclusion::Free, Journal::Fresh),
        DialectId::Postgres,
    );

    assert_eq!(status.classification, Classification::Fresh);
    assert_eq!(pending(&status), ["1", "2"]);
    assert!(status.blockers.is_empty());
}

#[test]
fn an_unmanaged_target_is_blocked_and_has_nothing_pending() {
    let entries = [imperative("1")];
    let catalog = catalog(&entries);

    let status = catalog.classify(
        inspection(Exclusion::Free, Journal::Unmanaged),
        DialectId::Postgres,
    );

    assert_eq!(status.classification, Classification::Unmanaged);
    assert!(status.pending.is_empty());
    assert_eq!(status.blockers, [Blocker::Unmanaged]);
}

#[test]
fn installed_history_leaves_the_rest_pending() {
    let entries = [imperative("1"), planned("2")];
    let catalog = catalog(&entries);
    let history = vec![installed(&catalog, "1", 1)];

    let status = catalog.classify(
        inspection(Exclusion::Free, managed(history, Vec::new())),
        DialectId::Postgres,
    );

    assert_eq!(status.classification, Classification::Managed);
    assert_eq!(pending(&status), ["2"]);
    assert_eq!(status.history.len(), 1);
    assert!(status.blockers.is_empty());
}

#[test]
fn missing_changed_duplicate_and_late_artifacts_are_each_reported() {
    let entries = [imperative("1"), imperative("2"), imperative("3")];
    let catalog = catalog(&entries);
    let changed = HistoryEntry {
        checksum: Checksum::from_bytes([1; 32]),
        ..installed(&catalog, "3", 3)
    };
    let changed_duplicate = HistoryEntry {
        checksum: Checksum::from_bytes([2; 32]),
        ..installed(&catalog, "1", 4)
    };
    let history = vec![
        installed(&catalog, "9", 1),
        installed(&catalog, "1", 2),
        changed_duplicate,
        changed,
    ];
    let catalog_checksum = |version: &str| {
        catalog
            .entries()
            .find(|entry| entry.version.to_string() == version)
            .expect("catalog entry")
            .checksum_for(DialectId::Postgres)
    };

    let status = catalog.classify(
        inspection(Exclusion::Free, managed(history, Vec::new())),
        DialectId::Postgres,
    );

    assert_eq!(
        status.blockers,
        [
            Blocker::Missing {
                version: "9".into(),
                checksum: Checksum::from_bytes([0; 32]),
            },
            Blocker::Duplicate(version("1")),
            Blocker::Changed {
                version: version("1"),
                installed: Checksum::from_bytes([2; 32]),
                catalog: catalog_checksum("1"),
            },
            Blocker::Changed {
                version: version("3"),
                installed: Checksum::from_bytes([1; 32]),
                catalog: catalog_checksum("3"),
            },
            Blocker::Late {
                version: version("2"),
                checksum: catalog_checksum("2"),
            },
        ]
    );
    assert_eq!(pending(&status), ["2"], "a late entry is still pending");
}

#[test]
fn running_attempts_make_the_target_uncertain() {
    let entries = [imperative("1"), imperative("2")];
    let catalog = catalog(&entries);
    let attempts = vec![
        attempt(4, Policy::TransactionalRequired),
        attempt(5, Policy::NonTransactional),
    ];

    let free = catalog.classify(
        inspection(Exclusion::Free, managed(Vec::new(), attempts.clone())),
        DialectId::Postgres,
    );
    let locked = catalog.classify(
        inspection(Exclusion::Locked, managed(Vec::new(), attempts)),
        DialectId::Postgres,
    );

    assert_eq!(free.classification, Classification::Uncertain);
    assert_eq!(
        free.blockers,
        [
            Blocker::Interrupted(attempt(4, Policy::TransactionalRequired)),
            Blocker::Unresolved(attempt(5, Policy::NonTransactional)),
        ]
    );
    assert_eq!(
        locked.blockers,
        [Blocker::Locked],
        "a live runner's attempts may be in progress"
    );
    assert_eq!(locked.attempts.len(), 2);
}

#[test]
fn an_owner_claim_makes_the_target_uncertain() {
    let entries = [imperative("1")];
    let catalog = catalog(&entries);

    let status = catalog.classify(
        inspection(Exclusion::Claimed, managed(Vec::new(), Vec::new())),
        DialectId::Postgres,
    );

    assert_eq!(status.classification, Classification::Uncertain);
    assert_eq!(status.blockers, [Blocker::Claimed]);
    assert_eq!(pending(&status), ["1"]);
}

#[test]
fn another_stream_is_not_compared() {
    let entries = [imperative("1")];
    let catalog = catalog(&entries);
    let journal = Journal::Managed(Records {
        stream: "other".into(),
        scheme: "numbered".into(),
        history: vec![installed(&catalog, "7", 1)],
        coverage: None,
        initialized: true,
        attempts: Vec::new(),
        unfinished: None,
    });

    let status = catalog.classify(inspection(Exclusion::Free, journal), DialectId::Postgres);

    assert_eq!(
        status.blockers,
        [Blocker::Stream {
            stream: "other".into(),
            scheme: "numbered".into(),
        }]
    );
    assert!(status.pending.is_empty());
}

#[test]
fn validation_checks_the_engine_offline() {
    let entries = [planned("1")];
    let supported = catalog(&entries);
    let nontransactional = Box::leak(Box::new(Metadata {
        policy: Policy::NonTransactional,
        ..*metadata("1", &[])
    }));
    let unsupported = [Entry::Planned(Planned(Scripted(nontransactional)))];
    let unsupported = catalog(&unsupported);

    assert!(supported.validate(Engine::Sqlite).is_ok());
    assert!(matches!(
        unsupported.validate(Engine::Sqlite),
        Err(ValidationError::Unsupported(version)) if version == "1"
    ));
    assert!(unsupported.validate(Engine::Postgres).is_ok());
}
