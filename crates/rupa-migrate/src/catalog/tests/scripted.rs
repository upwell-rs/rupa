use super::*;

/// A scripted migration as rupa-build generates it: metadata without
/// inputs, and a down body when `reversal` says so.
struct Scripted(&'static Metadata, Reversal);

impl MigrationInfo for Scripted {
    fn info(&self) -> &'static Metadata {
        self.0
    }

    fn reversal(&self) -> Reversal {
        self.1.clone()
    }
}

fn scripted(version: &'static str, policy: Policy, kind: MigrationKind) -> &'static Metadata {
    Box::leak(Box::new(Metadata {
        version,
        description: "scripted fixture",
        policy,
        kind,
        inputs: &[],
    }))
}

fn transactional() -> &'static Metadata {
    scripted(
        "1",
        Policy::TransactionalRequired,
        MigrationKind::Incremental,
    )
}

#[test]
fn a_scripted_migration_without_inputs_is_identified_by_its_metadata() {
    let original = digest(Scripted(transactional(), Reversal::Irreversible))
        .expect("scripted migrations need no inputs");
    let edited = digest(Scripted(
        Box::leak(Box::new(Metadata {
            description: "a reworded description",
            ..*transactional()
        })),
        Reversal::Irreversible,
    ))
    .expect("same metadata");

    assert_eq!(
        original, edited,
        "only the metadata identifies a scripted migration, and its description is not part of it"
    );
}

#[test]
fn a_scripted_migrations_policy_and_down_body_change_its_checksum() {
    let original = digest(Scripted(transactional(), Reversal::Irreversible)).expect("original");
    let variants = [
        Scripted(
            scripted("1", Policy::NonTransactional, MigrationKind::Incremental),
            Reversal::Irreversible,
        ),
        Scripted(transactional(), Reversal::Imperative),
        Scripted(
            scripted(
                "2",
                Policy::TransactionalRequired,
                MigrationKind::Incremental,
            ),
            Reversal::Irreversible,
        ),
    ];

    for (index, variant) in variants.into_iter().enumerate() {
        assert_ne!(
            digest(variant).expect("variant"),
            original,
            "metadata variant {index} must change the checksum"
        );
    }
}

#[test]
fn declared_inputs_of_a_hand_written_scripted_migration_are_still_hashed() {
    let declared = digest(Entry(metadata("1", "SELECT 1;"))).expect("declared");
    let edited = digest(Entry(metadata("1", "SELECT 2;"))).expect("edited");
    let undeclared = digest(Scripted(transactional(), Reversal::Irreversible)).expect("bare");

    assert_ne!(declared, edited);
    assert_ne!(declared, undeclared);
}

#[test]
fn an_entry_reports_whether_its_body_is_checksummed() {
    let migrations = [
        Scripted(transactional(), Reversal::Irreversible),
        Scripted(metadata("2", "SELECT 1;"), Reversal::Irreversible),
    ];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");
    let planned = [Planned(Fixture::new(
        Box::leak(Box::new(Metadata {
            inputs: &[],
            ..*metadata("1", "")
        })),
        || Plan::new().sql("SELECT 1"),
    ))];
    let planned =
        Catalog::new("primary", VersionScheme::Numbered, &planned).expect("valid catalog");

    let checksummed: Vec<_> = catalog
        .entries()
        .map(CatalogEntry::body_checksummed)
        .collect();

    assert_eq!(
        checksummed,
        [false, true],
        "a scripted body is checksummed only through inputs it declares"
    );
    assert!(planned.entries[0].body_checksummed(), "a plan is its body");
}
