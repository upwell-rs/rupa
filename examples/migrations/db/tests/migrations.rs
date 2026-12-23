//! Tests of the example database migrations against in-memory SQLite.

use rupa::drivers::sqlite::SqliteExecutor;
use rupa::migrate::sync::Session;
use rupa::migrate::{
    ApplyOptions, Blocker, Error, Init, MigrationInfo, MigrationKind, RevertTarget, RunError,
    Version,
};
use rupa_example_db::migrations::{ENTRIES, SCHEME, catalog};

fn version(text: &str) -> Version {
    SCHEME.parse(text).expect("version")
}

/// Replays every incremental instead of starting from the snapshot.
const REPLAY: ApplyOptions = ApplyOptions::new().init(Init::FullReplay);

/// Every note, as `(id, title, slug)`.
fn notes(connection: &mut SqliteExecutor) -> Vec<(i64, String, String)> {
    let mut statement = connection
        .connection()
        .prepare("SELECT id, title, slug FROM notes ORDER BY id")
        .expect("note query");

    statement
        .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
        .expect("notes")
        .collect::<Result<_, _>>()
        .expect("note rows")
}

fn columns(connection: &mut SqliteExecutor, table: &str) -> Vec<String> {
    let mut statement = connection
        .connection()
        .prepare("SELECT name FROM pragma_table_info(?1)")
        .expect("column query");

    statement
        .query_map([table], |row| row.get(0))
        .expect("columns")
        .collect::<Result<_, _>>()
        .expect("column names")
}

#[test]
fn discovered_catalog_applies_sql_single_file_and_directory_migrations_in_order() {
    let catalog = catalog().expect("generated catalog validates");
    let mut connection = SqliteExecutor::open_in_memory().expect("SQLite connection");

    let report = connection
        .apply_with(&catalog, &REPLAY)
        .expect("replay discovered migrations");

    assert_eq!(
        report
            .applied
            .iter()
            .map(ToString::to_string)
            .collect::<Vec<_>>(),
        ["1", "2", "3", "4", "5"]
    );

    let (title, slug): (String, String) = connection
        .connection()
        .query_row("SELECT title, slug FROM notes WHERE id = 1", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .expect("migrated note");

    assert_eq!(title, "HELLO; WORLD");
    assert_eq!(slug, "hello-world");

    let tagged: String = connection
        .connection()
        .query_row(
            "SELECT \"table\" || '.' || \"to\" FROM pragma_foreign_key_list('tags')",
            [],
            |row| row.get(0),
        )
        .expect("tags reference notes");

    assert_eq!(tagged, "notes.id");
}

#[test]
fn a_fresh_database_starts_from_the_snapshot_and_matches_a_replay() {
    let catalog = catalog().expect("generated catalog validates");
    let mut snapshotted = SqliteExecutor::open_in_memory().expect("SQLite connection");
    let mut replayed = SqliteExecutor::open_in_memory().expect("SQLite connection");

    let report = snapshotted
        .apply(&catalog)
        .expect("apply from the snapshot");

    replayed
        .apply_with(&catalog, &REPLAY)
        .expect("replay every incremental");

    assert_eq!(report.snapshot, Some(version("3")));
    assert_eq!(report.covered, [version("1"), version("2"), version("3")]);
    assert_eq!(report.applied, [version("4"), version("5")]);
    assert_eq!(notes(&mut snapshotted), notes(&mut replayed));
    assert_eq!(
        columns(&mut snapshotted, "notes"),
        columns(&mut replayed, "notes")
    );
    assert_eq!(
        columns(&mut snapshotted, "tags"),
        columns(&mut replayed, "tags")
    );
}

#[test]
fn descriptions_come_from_file_headers_and_inputs_exclude_them() {
    let infos: Vec<_> = ENTRIES.iter().map(MigrationInfo::info).collect();

    assert_eq!(
        infos.iter().map(|i| i.description).collect::<Vec<_>>(),
        [
            "Create the notes table with a seed row.",
            "Trim and uppercase note titles in Rust.",
            "Add a slug column derived from each title.",
            "Notes with normalized titles and slugs, as migrations 1 to 3 leave them.",
            "Create the tags table from its entity and index note slugs.",
            "Let a note be pinned to the top of the list.",
        ]
    );
    assert_eq!(
        infos.iter().map(|i| i.kind).collect::<Vec<_>>(),
        [
            MigrationKind::Incremental,
            MigrationKind::Incremental,
            MigrationKind::Incremental,
            MigrationKind::Snapshot,
            MigrationKind::Incremental,
            MigrationKind::Incremental,
        ],
        "the snapshot from `snapshots/` follows the incremental of its version"
    );
    assert_eq!(
        infos[0].inputs.iter().map(|i| i.path).collect::<Vec<_>>(),
        ["0001_create_notes.sql", "0001_create_notes.down.sql"],
        "a SQL migration's down file is part of its artifact"
    );
    assert!(
        [infos[1], infos[2], infos[4], infos[5]]
            .iter()
            .all(|i| i.inputs.is_empty()),
        "a Rust migration's code is never checksummed: its plan or metadata identifies it"
    );
    assert_eq!(
        ENTRIES
            .iter()
            .map(MigrationInfo::source)
            .collect::<Vec<_>>(),
        [
            Some("0001_create_notes.sql"),
            Some("0002_normalize_titles.rs"),
            Some("0003_add_slugs/mod.rs"),
            Some("0003_notes_with_slugs.sql"),
            Some("0004_create_tags.rs"),
            Some("0005_pin_notes.rs"),
        ],
        "reports still name each migration's source"
    );
    assert!(
        infos
            .iter()
            .flat_map(|i| i.inputs)
            .all(|input| !input.contents.starts_with("--") && !input.contents.starts_with("//!")),
        "description headers are not part of the checksummed inputs"
    );
}

#[test]
fn sql_planned_and_imperative_down_bodies_revert_the_newest_installations() {
    let catalog = catalog().expect("generated catalog validates");
    let mut connection = SqliteExecutor::open_in_memory().expect("SQLite connection");

    connection
        .apply_with(&catalog, &REPLAY)
        .expect("replay discovered migrations");

    let refused = connection.revert(&catalog, RevertTarget::Last(5));

    assert!(
        matches!(
            &refused,
            Err(RunError::Infrastructure { source: Error::Blocked(blockers), .. })
                if *blockers == [Blocker::Irreversible(version("2"))]
        ),
        "the irreversible Rust migration refuses the whole revert: {refused:?}"
    );

    let report = connection
        .revert(&catalog, RevertTarget::To(version("2")))
        .expect("revert the planned and directory migrations");

    assert_eq!(report.reverted, [version("5"), version("4"), version("3")]);
    assert_eq!(report.remaining, [version("1"), version("2")]);
    assert!(
        columns(&mut connection, "tags").is_empty(),
        "the down plan drops tags"
    );
    assert_eq!(columns(&mut connection, "notes"), ["id", "title"]);

    let reapplied = connection
        .apply(&catalog)
        .expect("reapply the reverted migrations");

    assert_eq!(
        reapplied.applied,
        [version("3"), version("4"), version("5")]
    );
}
