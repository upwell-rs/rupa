use super::discover::Body;
use super::*;

/// The generated catalog of `fixture`, with its location masked so that
/// catalogs of two fixtures compare by what they declare.
fn generated(fixture: &Fixture) -> String {
    let source = Migrations::new("primary")
        .generate(fixture.path())
        .expect("generated catalog");
    let root = fixture.path().to_str().expect("UTF-8 fixture path");

    source.replace(root, "<migrations>")
}

#[test]
fn editing_a_scripted_body_keeps_its_generated_identity() {
    let original = Fixture::new(&[
        (
            "1_backfill.rs",
            "//! Backfill.\npub struct Backfill;\nimpl<S> Migration<S> for Backfill { fn up() { step(1) } }\n",
        ),
        (
            "2_split/mod.rs",
            "mod helper;\npub struct Split;\nimpl<S> Migration<S> for Split {}\n",
        ),
        ("2_split/helper.rs", "pub(super) fn step() {}\n"),
        ("2_split/seed.txt", "alpha\n"),
    ]);
    let edited = Fixture::new(&[
        (
            "1_backfill.rs",
            "//! Backfill.\npub struct Backfill;\nimpl<S> Migration<S> for Backfill { fn up() { step(2); step(3) } }\n",
        ),
        (
            "2_split/mod.rs",
            "mod helper;\npub struct Split;\nimpl<S> Migration<S> for Split { fn up() { helper::step() } }\n",
        ),
        ("2_split/helper.rs", "pub(super) fn step() { todo!() }\n"),
        ("2_split/seed.txt", "beta\n"),
    ]);

    let original = generated(&original);

    assert_eq!(
        original,
        generated(&edited),
        "a scripted migration's code is not part of its identity"
    );

    for expected in [
        "inputs: &[],",
        "::std::option::Option::Some(\"1_backfill.rs\")",
        "::std::option::Option::Some(\"2_split/mod.rs\")",
    ] {
        assert!(
            original.contains(expected),
            "missing {expected:?} in:\n{original}"
        );
    }
}

#[test]
fn a_scripted_migrations_helpers_are_not_read_as_inputs() {
    let fixture = Fixture::new(&[
        (
            "2_data/mod.rs",
            "pub struct Data;\nimpl<S> Migration<S> for Data {}\n",
        ),
        ("2_data/we:ird.txt", "x\rY"),
    ]);

    std::fs::write(fixture.path().join("2_data/seed.bin"), [0xff, 0xfe, 0x00])
        .expect("write binary helper");

    let artifacts = fixture
        .discover(VersionScheme::Numbered)
        .expect("helpers are compiled, not hashed");

    assert!(
        matches!(&artifacts[0].body, Body::Rust { source, .. } if source == "2_data/mod.rs"),
        "{artifacts:?}"
    );
}

#[test]
fn a_sql_migration_always_declares_its_script() {
    let fixture = Fixture::new(&[
        ("1_described.sql", "-- Only a description.\n"),
        ("2_notes.sql", "CREATE TABLE notes (id INTEGER);\n"),
        ("2_notes.down.sql", "DROP TABLE notes;\n"),
    ]);

    let source = generated(&fixture);

    for expected in [
        "inputs: &[super::__rupa_migrate::ArtifactInput::new(\"1_described.sql\", SQL)],",
        "inputs: &[super::__rupa_migrate::ArtifactInput::new(\"2_notes.sql\", SQL), super::__rupa_migrate::ArtifactInput::new(\"2_notes.down.sql\", DOWN)],",
    ] {
        assert!(
            source.contains(expected),
            "missing {expected:?} in:\n{source}"
        );
    }
}
