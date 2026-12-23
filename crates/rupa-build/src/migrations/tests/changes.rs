//! Discovering a migration of `schema_change!`.

use super::discover::Body;
use super::*;
use crate::SourcePosition;

/// A change with a step no migration has, after a doc comment of two lines
/// and in a `transaction` block.
const UNKNOWN_STEP: &str = r#"//! Create the tags.

rupa::schema_change! {
    pub CreateTags;

    up {
        /// What a note
        /// is about.
        create_table "tags" { #[id] id: i64 }
        transaction {
            truncate_table "tags";
        }
    }
}
"#;

/// The place at `line` and `column`.
fn at(line: u32, column: u32) -> SourcePosition {
    SourcePosition { line, column }
}

const CREATE: &str = "//! Create the tags.\n\nrupa::schema_change! {\n    pub CreateTags;\n    \
                      up { create_table \"tags\" { #[id] id: i64 } }\n    \
                      down { drop_table \"tags\"; }\n}\n";

/// The error of a migration `0001_create_tags.rs` of `source`.
fn refusal(source: &str) -> Error {
    Fixture::new(&[("0001_create_tags.rs", source)])
        .discover(VersionScheme::Numbered)
        .expect_err("the migration is refused")
}

#[test]
fn a_change_is_a_planned_migration_with_its_down() {
    let fixture = Fixture::new(&[("0001_create_tags.rs", CREATE)]);
    let artifacts = fixture
        .discover(VersionScheme::Numbered)
        .expect("valid directory");
    let source = Migrations::new("primary")
        .generate(fixture.path())
        .expect("generated catalog");

    let Body::Rust {
        kind,
        change: Some(change),
        ..
    } = &artifacts[0].body
    else {
        panic!("not a change: {:?}", artifacts[0]);
    };

    assert!(kind.planned && change.down.is_some());

    for expected in [
        "Create the tags.",
        "__rupa_migrate::Planned<m1_create_tags::CreateTags>",
        "fn entity_attributes(&self) -> &'static [__rupa_migrate::EntityAttributes] {",
        "::ENTITY_ATTRIBUTES\n",
    ] {
        assert!(
            source.contains(expected),
            "missing {expected:?} in:\n{source}"
        );
    }
}

#[test]
fn one_file_is_one_change() {
    let error = refusal(&format!(
        "{CREATE}rupa::schema_change! {{ DropTags; up {{ drop_table \"tags\"; }} }}\n"
    ));

    assert!(
        matches!(&error, Error::Parse { path, .. } if path == "0001_create_tags.rs")
            && error.to_string().contains("one file is one migration"),
        "{error}"
    );
}

#[test]
fn a_change_names_its_migration_as_the_file_does() {
    let error = refusal(&CREATE.replace("CreateTags", "CreateTag"));

    assert!(
        matches!(
            &error,
            Error::ChangeName { at: place, found, expected, .. }
                if *place == at(4, 9) && found == "CreateTag" && expected == "CreateTags"
        ),
        "{error}"
    );
    assert!(
        error.to_string().starts_with("0001_create_tags.rs:4:9: "),
        "{error}"
    );
}

#[test]
fn a_change_cannot_be_scripted_too() {
    let error = refusal(&format!(
        "{CREATE}impl<S> Migration<S> for CreateTags {{}}\n"
    ));

    assert!(matches!(error, Error::MixedKinds(_)), "{error}");
}

#[test]
fn an_error_of_the_steps_names_what_is_wrong() {
    let unknown = refusal(&CREATE.replace("i64", "Label")).to_string();
    let in_down = refusal(&CREATE.replace("drop_table", "#[serde(skip)] drop_table")).to_string();

    assert!(unknown.contains("`Label`"), "{unknown}");
    assert!(in_down.contains("0001_create_tags.rs"), "{in_down}");
}

#[test]
fn a_snapshot_has_no_down() {
    let error = Fixture::new(&[("0001_create_tags.snapshot.rs", CREATE)])
        .discover(VersionScheme::Numbered)
        .expect_err("a snapshot can't be reverted");

    assert!(matches!(error, Error::SnapshotDown(_)), "{error}");
}

#[test]
fn a_refused_step_names_its_line_and_column() {
    let error = refusal(UNKNOWN_STEP);

    assert!(
        matches!(&error, Error::Parse { at: place, .. } if *place == at(11, 13)),
        "{error}"
    );
    assert!(
        error
            .to_string()
            .starts_with("0001_create_tags.rs:11:13: unknown step `truncate_table`"),
        "{error}"
    );
}

#[test]
fn every_error_of_a_parse_is_shown_at_its_place() {
    let tokens: Vec<_> = "one\n  two"
        .parse::<proc_macro2::TokenStream>()
        .expect("two words")
        .into_iter()
        .collect();
    let mut errors = syn::Error::new(tokens[0].span(), "first");

    errors.combine(syn::Error::new(tokens[1].span(), "second"));

    assert_eq!(
        Error::parse("1_a.rs", errors).to_string(),
        "1_a.rs:1:1: first\n1_a.rs:2:3: second"
    );
}
