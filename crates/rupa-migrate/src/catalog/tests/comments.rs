//! Checksums and script validation of table and column comments.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ColumnType, Table};

use super::plans::{NOTES, assert_distinct_digests, notes, plan_digest, planless};
use super::*;

const TEXT: &str = "Text";

/// A plan and its pinned checksum.
type Pinned = (fn() -> Plan, &'static str);

fn slug() -> ColumnDef {
    ColumnDef::new("slug", ColumnType::VarChar(80)).nullable()
}

/// `notes` with `TEXT` on the column at `position`.
fn commented_at(position: usize) -> Table {
    let mut table = notes();

    table.columns[position].comment = Some(TEXT);

    table
}

/// Pins the encodings of comments, which `schema_encoding_is_stable` cannot
/// reach. Changing one of these values changes applied checksums: it needs a
/// new `CHECKSUM_FORMAT`, never an updated expectation.
#[test]
fn comment_encodings_are_stable() {
    let cases: [Pinned; 7] = [
        (
            || Plan::new().create_table(notes().comment(TEXT)),
            "a8fee29c244001fbe8ae3b8442870ea6da210faa02453b7dfbeacf31d5c96aa1",
        ),
        (
            || Plan::new().create_table(commented_at(1)),
            "cd47d057512e607905bab7a3d0836494a1b919d473aca69e3dbd9affb132f622",
        ),
        (
            || Plan::new().create_table(commented_at(1).comment("Notes")),
            "1b7b2cd74acfed8606fba9802eb144250ce14a6fa7ab74be56727a351c16640a",
        ),
        (
            || Plan::new().add_column_to(NOTES, slug().comment(TEXT)),
            "ceb2e037603782ab5634b59edd01825585d279894d576a69100328f2b3474227",
        ),
        (
            || Plan::new().comment_table(NOTES, Some(TEXT)),
            "0eefd8597803efe8945123d6fb1a2fa622daff412729539abfb382d9e45de591",
        ),
        (
            || Plan::new().comment_column(NOTES, slug().comment(TEXT)),
            "2c247986a28b0b96a65ea86afae53fb4c65133f4b6cf0e86cd9eedbb015e09f8",
        ),
        (
            || {
                Plan::new()
                    .comment_table(NOTES, None)
                    .comment_column(NOTES, slug())
            },
            "6e1ff51bffdf3aee0eb9bf12c801e331fc64a4d790c9755a2a0a78ab297a2c9f",
        ),
    ];
    let digests = cases.map(|(plan, _)| plan_digest(plan).to_string());

    assert_eq!(digests, cases.map(|(_, pinned)| pinned));
}

#[test]
fn where_a_comment_sits_and_what_it_says_are_checksummed() {
    let tables: [fn() -> Plan; 7] = [
        || Plan::new().create_table(notes()),
        || Plan::new().create_table(notes().comment(TEXT)),
        || Plan::new().create_table(notes().comment("")),
        || Plan::new().create_table(notes().comment("Other")),
        || Plan::new().create_table(commented_at(0)),
        || Plan::new().create_table(commented_at(1)),
        || Plan::new().create_table(commented_at(0).comment(TEXT)),
    ];
    let alterations: [fn() -> Plan; 12] = [
        || Plan::new().add_column_to(NOTES, slug()),
        || Plan::new().add_column_to(NOTES, slug().comment(TEXT)),
        || Plan::new().add_column_to(NOTES, slug().comment("Other")),
        || Plan::new().comment_table(NOTES, None),
        || Plan::new().comment_table(NOTES, Some("")),
        || Plan::new().comment_table(NOTES, Some(TEXT)),
        || Plan::new().comment_table(TableRef::new("other"), Some(TEXT)),
        || Plan::new().comment_column(NOTES, slug()),
        || Plan::new().comment_column(NOTES, slug().comment("")),
        || Plan::new().comment_column(NOTES, slug().comment(TEXT)),
        || Plan::new().comment_column(NOTES, slug().not_null().comment(TEXT)),
        || Plan::new().comment_column(TableRef::new("other"), slug().comment(TEXT)),
    ];

    assert_distinct_digests(&tables, "a table's comments are part of its identity");
    assert_distinct_digests(&alterations, "a changed comment is part of the identity");
}

/// Comment text is data to every script grammar, whatever it spells, and a
/// comment-only operation is a script SQLite's grammar accepts.
#[test]
fn rendered_comments_pass_the_script_grammar() {
    const TRICKY: &str = "it's _rupa_x; COMMIT; -- /*! SET x */ $$";

    let migrations = [Planned(Fixture::new(planless(), || {
        Plan::new()
            .create_table(notes().column(slug().comment(TRICKY)).comment(TRICKY))
            .add_column_to(
                NOTES,
                ColumnDef::new("summary", ColumnType::Text)
                    .nullable()
                    .comment(TRICKY),
            )
            .comment_table(NOTES, Some(TRICKY))
            .comment_column(NOTES, slug().comment(TRICKY))
            .comment_table(NOTES, None)
            .comment_column(NOTES, slug())
    }))];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");

    for dialect in [DialectId::Postgres, DialectId::MySql, DialectId::Sqlite] {
        let checked = catalog.check(dialect, &[Policy::TransactionalRequired]);

        assert!(checked.is_ok(), "{dialect:?}: {checked:?}");
    }
}

/// Nontransactional PostgreSQL scripts are sent one statement at a time.
#[test]
fn a_commented_table_splits_into_its_statements_on_postgres() {
    let plan = Plan::new().create_table(commented_at(1).comment("a; b"));
    let sql = render(&plan.operations()[0], DialectId::Postgres).expect("a valid script");
    let statements: Vec<_> = crate::split_script(&sql, DialectId::Postgres)
        .expect("a splittable script")
        .into_iter()
        .map(|range| sql[range].trim())
        .collect();

    assert_eq!(statements.len(), 3, "{statements:?}");
    assert!(statements[0].starts_with("CREATE TABLE "));
    assert_eq!(
        statements[1..],
        [
            r#"COMMENT ON TABLE "notes" IS 'a; b'"#,
            r#"COMMENT ON COLUMN "notes"."title" IS 'Text'"#,
        ]
    );
}
