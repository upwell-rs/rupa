//! Generating the types a directory's migrations leave behind.

use super::super::types::generate;
use super::*;
use crate::schema::Warning;
use crate::{Engine, Planned, SchemaError, SchemaOptions, SourcePosition};

const NOTES: (&str, &str) = (
    "0001_create_notes.sql",
    "CREATE TABLE notes (id INTEGER PRIMARY KEY, title TEXT NOT NULL);\n",
);
const PLANNED: (&str, &str) = (
    "0002_add_tags.rs",
    "pub struct AddTags;\nimpl PlannedMigration for AddTags {}\n",
);
const SCRIPT: &str = "pub struct Trim;\nimpl Migration<S> for Trim {}\n";
const SNAPSHOT: (&str, &str) = (
    "0003_all.snapshot.sql",
    "CREATE TABLE notes (id INTEGER PRIMARY KEY, body TEXT);\n",
);

/// The types of the migrations of `files` on SQLite, and the warnings.
fn types(files: &[(&str, &str)], options: SchemaOptions) -> Result<(String, Vec<String>), Error> {
    let mut warnings = Vec::new();
    let source = types_into(files, &options, &mut warnings)?;

    Ok((source, warnings.iter().map(Warning::to_string).collect()))
}

/// The types of the migrations of `files`, whose warnings go to `warnings`.
fn types_into(
    files: &[(&str, &str)],
    options: &SchemaOptions,
    warnings: &mut Vec<Warning>,
) -> Result<String, Error> {
    let fixture = Fixture::new(files);
    let artifacts = fixture.discover(VersionScheme::Numbered)?;

    generate(&artifacts, options, warnings)
}

fn sqlite() -> SchemaOptions {
    SchemaOptions::new(Engine::Sqlite)
}

/// The `SchemaError` of `files`, with the message that shows.
fn refusal(files: &[(&str, &str)]) -> (SchemaError, String) {
    match types(files, sqlite()).expect_err("the migrations are refused") {
        Error::Schema(error) => {
            let message = error.to_string();

            (error, message)
        }
        error => panic!("not a schema error: {error}"),
    }
}

#[test]
fn a_planned_migration_is_refused_or_ignored_with_a_warning() {
    let (error, message) = refusal(&[NOTES, PLANNED]);

    assert!(
        matches!(error, SchemaError::PlannedRust { .. }) && message.contains("0002_add_tags.rs"),
        "{message}"
    );

    let (source, warnings) = types(&[NOTES, PLANNED], sqlite().planned(Planned::Ignore))
        .expect("the planned migration is left out");

    assert!(source.contains("pub struct Notes {"), "{source}");
    assert!(
        warnings.len() == 1 && warnings[0].contains("0002_add_tags.rs"),
        "{warnings:?}"
    );
}

#[test]
fn a_schema_change_of_the_crate_is_read() {
    let change = "rupa::schema_change! { AddTags; up {
        alter_table \"notes\" {
            /// What a note is about.
            #[serde(skip)] add tag: Option<String>;
        }
    } }\n";
    let skipped = format!("//! rupa: {{ schema: none }}\n{change}");
    let missing = change.replace("notes", "missing");
    let (source, warnings) =
        types(&[NOTES, ("0002_add_tags.rs", change)], sqlite()).expect("the steps are read");

    assert!(
        source.contains("#[doc = \" What a note is about.\"]")
            && source.contains("    #[serde(skip)]\n    pub tag: "),
        "{source}"
    );
    assert!(warnings.is_empty(), "{warnings:?}");

    let (source, _) =
        types(&[NOTES, ("0002_add_tags.rs", &skipped)], sqlite()).expect("the header skips it");

    assert!(!source.contains("tag"), "{source}");

    let (error, message) = refusal(&[NOTES, ("0002_add_tags.rs", &missing)]);

    assert!(
        matches!(error, SchemaError::Step { at, .. } if (at.line, at.column) == (4, 28))
            && message.contains("0002_add_tags.rs:4:28, step 1: "),
        "{message}"
    );
}

#[test]
fn a_migration_older_than_a_snapshot_is_not_read() {
    let (source, warnings) = types(
        &[NOTES, PLANNED, ("0003_trim.rs", SCRIPT), SNAPSHOT],
        sqlite(),
    )
    .expect("the snapshot covers them");

    assert!(
        source.contains("pub body:") && !source.contains("pub title:"),
        "{source}"
    );
    assert!(warnings.is_empty(), "{warnings:?}");
}

#[test]
fn a_scripted_migration_needs_the_header() {
    let header = format!("//! rupa: {{ schema: none }}\n{SCRIPT}");
    let (error, message) = refusal(&[NOTES, ("0002_trim.rs", SCRIPT)]);

    assert!(
        matches!(error, SchemaError::Scripted { .. }) && message.contains("schema: none"),
        "{message}"
    );

    types(&[NOTES, ("0002_trim.rs", &header)], sqlite()).expect("the header skips it");
}

#[test]
fn a_sql_migration_with_the_header_is_skipped() {
    let skipped = (
        "0002_vacuum.sql",
        "-- rupa: { schema: none }\nsomething rupa can't read;\n",
    );

    types(&[NOTES, skipped], sqlite()).expect("it is not read");
}

#[test]
fn an_unreadable_statement_is_refused_with_its_line_in_the_file() {
    let broken = (
        "0002_broken.sql",
        "-- A description.\n\nDROP TABLE missing;\n",
    );
    let (error, message) = refusal(&[NOTES, broken]);

    assert!(
        matches!(error, SchemaError::Script(_))
            && message.contains("0002_broken.sql")
            && message.contains("line 3"),
        "{message}"
    );
}

#[test]
fn a_snapshot_that_cannot_be_read_needs_what_it_covers() {
    let (error, message) = refusal(&[("0002_all.snapshot.rs", SCRIPT)]);

    assert!(matches!(error, SchemaError::Uncovered { .. }), "{message}");
}

#[test]
fn the_header_is_no_part_of_the_checksummed_script_and_is_generated() {
    let script = "UPDATE notes SET title = '';\n";
    let header = format!("-- rupa: {{ schema: none }}\n{script}");
    let source = |contents: &str| {
        let fixture = Fixture::new(&[("0001_clear.sql", contents)]);

        Migrations::new("primary")
            .generate(fixture.path())
            .expect("a catalog")
            .replace(&fixture.path().display().to_string(), "")
    };
    let marked = source(&header);
    let analyzed: Vec<&str> = marked
        .lines()
        .filter(|line| !line.contains("SchemaEffect") && line.trim() != "}" && !line.is_empty())
        .collect();
    let unmarked = source(script);

    assert!(marked.contains("SchemaEffect::None"), "{marked}");
    assert_eq!(
        analyzed,
        unmarked
            .lines()
            .filter(|line| line.trim() != "}" && !line.is_empty())
            .collect::<Vec<_>>()
    );
}

#[test]
fn a_statement_of_a_snapshot_is_refused_with_the_snapshots_path() {
    let (_, message) = refusal(&[
        ("0003_notes.sql", "SELECT 1;\n"),
        ("snapshots/0003_notes.sql", "DROP TABLE missing;\n"),
    ]);

    assert!(message.contains("snapshots/0003_notes.sql"), "{message}");
}

#[test]
fn a_failure_keeps_the_warnings_that_may_tell_why() {
    let later = ("0003_alter.sql", "ALTER TABLE tags ADD COLUMN name TEXT;\n");
    let mut warnings = Vec::new();

    types_into(
        &[NOTES, PLANNED, later],
        &sqlite().planned(Planned::Ignore),
        &mut warnings,
    )
    .expect_err("there is no table `tags`");

    assert!(
        matches!(
            warnings.as_slice(),
            [Warning::PlannedIgnored { migration }] if migration.ends_with("0002_add_tags.rs")
        ),
        "{warnings:?}"
    );
}

/// A change whose last step is on a table no migration creates, below a
/// `transaction` block and a doc comment of two lines.
const MISSING_TABLE: &str = r#"rupa::schema_change! {
    AddTags;

    up {
        transaction {
            alter_table "notes" { add tag: Option<String>; }
        }

        /// Of a table
        /// that isn't there.
        alter_table "missing" {
            add other: Option<String>;
        }
    }
}
"#;

/// The commit that ends the block is a step of the plan, so the refused one
/// is the third.
#[test]
fn a_step_that_cannot_follow_names_its_line_and_column() {
    let (error, message) = refusal(&[NOTES, ("0002_add_tags.rs", MISSING_TABLE)]);
    let expected = SourcePosition {
        line: 12,
        column: 13,
    };

    assert!(
        matches!(&error, SchemaError::Step { at, source } if *at == expected && source.step == Some(3)),
        "{message}"
    );
    assert!(
        message.contains("0002_add_tags.rs:12:13, step 3: "),
        "{message}"
    );
}

/// Changes whose attribute is on a table no migration creates: one with a
/// step after the attribute, and two with none.
const MISSING_ATTRIBUTED: [(&str, u32, u32); 3] = [
    (
        r#"rupa::schema_change! {
    AddTags;
    up {
        #[derive(Debug)]
        alter_table "usres" { add a: Option<i32>; }
    }
}
"#,
        5,
        9,
    ),
    (
        r#"rupa::schema_change! {
    AddTags;
    up {
        #[derive(Debug)] alter_table "usres" {}
    }
}
"#,
        4,
        26,
    ),
    (
        r#"rupa::schema_change! {
    AddTags;
    up {
        #[derive(Debug)]
        alter_table "usres" {}
        alter_table "notes" { add tag: Option<String>; }
    }
}
"#,
        5,
        9,
    ),
];

#[test]
fn a_refused_attribute_names_the_line_and_column_of_its_step() {
    for (change, line, column) in MISSING_ATTRIBUTED {
        let (error, message) = refusal(&[NOTES, ("0002_add_tags.rs", change)]);
        let expected = SourcePosition { line, column };

        assert!(
            matches!(&error, SchemaError::Step { at, .. } if *at == expected),
            "{change}\n{message}"
        );
        assert!(message.contains("`usres`"), "{message}");
    }
}
