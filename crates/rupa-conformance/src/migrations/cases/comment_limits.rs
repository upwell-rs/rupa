use rupa::DialectId;
use rupa::migrate::Planned;
use rupa::sql::SchemaError;

use super::comments::{has_column_comment, has_table_comment};
use super::support::{dialect, planned, refused_at_preflight};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{
    Plans, VAULTS, create_vaults_with_a_column_comment, create_vaults_with_a_column_comment_of,
    create_vaults_with_a_table_comment, create_vaults_with_a_table_comment_of,
};

/// Applies the plan and expects it to go through.
fn applies<H: Harness>(h: &H, plan: fn() -> rupa::migrate::Plan) {
    let entries = [Planned(Plans(planned::<H>("1"), plan))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("a comment MySQL keeps applies");
}

/// Asserts that preflight refused `plan` with `expected`, and that nothing was
/// created.
fn assert_refused<H: Harness>(h: &H, plan: fn() -> rupa::migrate::Plan, expected: SchemaError) {
    let error = refused_at_preflight(h, plan);

    assert_eq!(error, expected);
    assert!(!h.table_exists("vaults"));
}

/// MySQL caps the length of a comment, 2048 characters for a table's and
/// 1024 for a column's. A server outside strict mode would cut longer text
/// and record the migration anyway, so preflight refuses it before anything
/// is sent, in any `sql_mode`, and a comment at the limit applies.
pub(super) fn case_preflight_refuses_comments_that_are_too_long<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::MySql {
        return;
    }

    applies(h, || create_vaults_with_a_table_comment_of(2048));
    assert!(h.table_exists("vaults"));
    h.reset();

    assert_refused(
        h,
        || create_vaults_with_a_table_comment_of(2049),
        SchemaError::CommentLength {
            table: VAULTS,
            column: None,
            limit: 2048,
        },
    );
    h.reset();

    applies(h, || create_vaults_with_a_column_comment_of(1024));
    h.reset();

    assert_refused(
        h,
        || create_vaults_with_a_column_comment_of(1025),
        SchemaError::CommentLength {
            table: VAULTS,
            column: Some("label"),
            limit: 1024,
        },
    );
}

/// MySQL stores comments as `utf8mb3` and replaces a character above U+FFFF
/// with `?`, warning only, even in strict mode. Preflight refuses such a
/// comment before anything is sent, while `é` and `漢` apply and are stored
/// unchanged.
pub(super) fn case_preflight_refuses_comment_characters_mysql_cannot_keep<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::MySql {
        return;
    }

    assert_refused(
        h,
        || create_vaults_with_a_table_comment("key \u{1F511}"),
        SchemaError::CommentCharacter {
            table: VAULTS,
            column: None,
            character: '\u{1F511}',
        },
    );
    h.reset();

    assert_refused(
        h,
        || create_vaults_with_a_column_comment("key \u{1F511}"),
        SchemaError::CommentCharacter {
            table: VAULTS,
            column: Some("label"),
            character: '\u{1F511}',
        },
    );
    h.reset();

    applies(h, || create_vaults_with_a_table_comment("\u{e9} \u{6F22}"));
    assert!(has_table_comment(h, "vaults", Some("\u{e9} \u{6F22}")));
    h.reset();

    applies(h, || create_vaults_with_a_column_comment("\u{e9} \u{6F22}"));
    assert!(has_column_comment(
        h,
        "vaults",
        "label",
        Some("\u{e9} \u{6F22}")
    ));
}
