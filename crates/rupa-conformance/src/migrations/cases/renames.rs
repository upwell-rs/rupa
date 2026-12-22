use rupa::migrate::{Error, Planned, Recovery, RecoveryAction, RunError, ValidationError};
use rupa::{DialectId, Execute as _, raw};

use super::support::{dialect, history, mysql_checks, planned};
use super::{Harness, Recover, Session, catalog, versions};
use crate::migrations::fixture::{
    Plans, add_credential_tag, create_credentials, create_stock, rename_credential_tag,
    rename_credential_tag_onto_note, rename_stock_qty,
};

/// Inserts a valid credential keyed by `key` with raw bytes in `column`,
/// the two-byte tag under its current name, and whether the database
/// accepted it.
fn add_tagged<H: Harness>(h: &H, key: u8, column: &'static str, tag: &[u8]) -> bool {
    let session = h.connect();
    let sql = match column {
        "tag" => "INSERT INTO credentials (digest, secret, handle, tag) VALUES (",
        _ => "INSERT INTO credentials (digest, secret, handle, label) VALUES (",
    };

    wait!(
        h,
        raw()
            .sql(sql)
            .bind(vec![key; 4])
            .sql(", ")
            .bind(vec![key])
            .sql(", 'tagged', ")
            .bind(tag.to_vec())
            .sql(")")
            .affected()
            .execute(&session)
    )
    .is_ok()
}

/// Asserts that `column` holds exactly two bytes, inserting one credential
/// keyed by `key`.
fn assert_two_bytes<H: Harness>(h: &H, key: u8, column: &'static str) {
    assert!(
        !add_tagged(h, key, column, &[1]),
        "{column}: one byte is too short"
    );
    assert!(
        !add_tagged(h, key, column, &[1, 2, 3]),
        "{column}: three bytes are too long"
    );
    assert!(
        add_tagged(h, key, column, &[1, 2]),
        "{column}: two bytes fit"
    );
}

/// A `[u8; N]` column renames on every dialect and keeps refusing values of
/// any other length. On MySQL, whose `RENAME COLUMN` a check blocks, the
/// engine re-creates rupa's length check over the new name, under its old
/// name, in the same `ALTER TABLE`.
pub(super) fn case_a_fixed_length_column_renames_with_its_check<H: Harness>(h: &mut H) {
    let tagged = [
        Planned(Plans(planned::<H>("1"), create_credentials)),
        Planned(Plans(planned::<H>("2"), add_credential_tag)),
    ];
    let renamed = [
        Planned(Plans(planned::<H>("1"), create_credentials)),
        Planned(Plans(planned::<H>("2"), add_credential_tag)),
        Planned(Plans(planned::<H>("3"), rename_credential_tag)),
    ];
    let is_mysql = dialect(h) == DialectId::MySql;

    wait!(h, h.connect().apply(&catalog(&tagged))).expect("a tagged credential table");

    let checks = is_mysql.then(|| mysql_checks(h, "credentials"));
    let report =
        wait!(h, h.connect().apply(&catalog(&renamed))).expect("the checked column renames");

    assert_eq!(versions(&report), ["3"]);
    assert!(!add_tagged(h, 1, "tag", &[1, 2]), "the old name is gone");
    assert_two_bytes(h, 2, "label");
    assert_eq!(
        is_mysql.then(|| mysql_checks(h, "credentials")),
        checks,
        "MySQL keeps one check per checked column"
    );
}

/// A user-written CHECK on the renamed column is never rewritten. MySQL
/// cannot rename the column while the check uses it, so the engine refuses
/// the rename with a typed error naming the check, before sending anything:
/// the attempt fails cleanly and the table is unchanged. The other dialects
/// rename the column and carry the check over.
pub(super) fn case_a_user_check_on_a_renamed_column_is_never_rewritten<H: Harness>(h: &mut H) {
    let entries = [
        Planned(Plans(planned::<H>("1"), create_stock)),
        Planned(Plans(planned::<H>("2"), rename_stock_qty)),
    ];
    let result = wait!(h, h.connect().apply(&catalog(&entries)));
    let insert = |column: &str, qty: i64| {
        let session = h.connect();

        wait!(
            h,
            raw()
                .sql(if column == "qty" {
                    "INSERT INTO stock (id, qty) VALUES ("
                } else {
                    "INSERT INTO stock (id, amount) VALUES ("
                })
                .bind(qty)
                .sql(", ")
                .bind(qty)
                .sql(")")
                .affected()
                .execute(&session)
        )
        .is_ok()
    };

    if dialect(h) != DialectId::MySql {
        assert_eq!(
            versions(&result.expect("the rename carries the check")),
            ["1", "2"]
        );
        assert!(!insert("amount", 0), "the check follows the column");
        assert!(insert("amount", 1));

        return;
    }

    match result {
        Err(RunError::Migration {
            version,
            source:
                Error::Validation(ValidationError::CheckedRename {
                    table,
                    column,
                    constraint,
                }),
            cleanup,
            ..
        }) => {
            assert_eq!(version.to_string(), "2");
            assert_eq!(
                (table.as_str(), column.as_str(), constraint.as_str()),
                ("stock", "qty", "stock_positive")
            );
            assert!(cleanup.is_empty(), "nothing was sent: {cleanup:?}");
        }
        other => panic!("the rename must be refused by the check's name: {other:?}"),
    }

    assert_eq!(history(h), ["1"]);
    assert_eq!(
        h.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'up' AND status = 'failed'"),
        1
    );
    assert!(!insert("qty", 0), "the column keeps its name and its check");
    assert!(insert("qty", 1));
}

/// A rename that fails leaves the column and its length check as they
/// were. It renames onto a column added outside the migrations, which only
/// the database knows of. MySQL runs the drop, the rename and the re-created check as one
/// atomic `ALTER TABLE`, so the attempt is unresolved only because MySQL
/// commits DDL: the operator confirms the table is unchanged, records the
/// attempt restored, and applies the corrected artifact.
pub(super) fn case_a_failed_checked_rename_leaves_the_column_as_it_was<H: Harness>(h: &mut H) {
    let tagged = [
        Planned(Plans(planned::<H>("1"), create_credentials)),
        Planned(Plans(planned::<H>("2"), add_credential_tag)),
    ];
    let failing = [
        Planned(Plans(planned::<H>("1"), create_credentials)),
        Planned(Plans(planned::<H>("2"), add_credential_tag)),
        Planned(Plans(planned::<H>("3"), rename_credential_tag_onto_note)),
    ];
    let corrected = [
        Planned(Plans(planned::<H>("1"), create_credentials)),
        Planned(Plans(planned::<H>("2"), add_credential_tag)),
        Planned(Plans(planned::<H>("3"), rename_credential_tag)),
    ];
    let failing = catalog(&failing);
    let corrected = catalog(&corrected);

    wait!(h, h.connect().apply(&catalog(&tagged))).expect("a tagged credential table");
    h.execute("ALTER TABLE credentials ADD COLUMN note INTEGER");

    let failed = wait!(h, h.connect().apply(&failing)).expect_err("the name is taken");
    let unresolved = match &failed {
        RunError::Migration {
            version, cleanup, ..
        } => {
            assert_eq!(version.to_string(), "3");

            match cleanup.as_slice() {
                [] => None,
                [Error::Uncertain(attempt)] => Some(*attempt),
                other => panic!("only the failed attempt is unresolved: {other:?}"),
            }
        }
        other => panic!("the rename fails in its body: {other}"),
    };

    assert_eq!(
        unresolved.is_some(),
        dialect(h) == DialectId::MySql,
        "only MySQL, which commits DDL, leaves the attempt unresolved"
    );
    assert_eq!(history(h), ["1", "2"]);
    assert_two_bytes(h, 1, "tag");

    if let Some(attempt) = unresolved {
        let restored = Recovery::new(
            RecoveryAction::Restored(attempt),
            "the atomic ALTER TABLE failed; credentials.tag is unchanged",
        );

        wait!(h, corrected.recover(h.connect(), &restored)).expect("the attempt is restored");
    }

    let report = wait!(h, h.connect().apply(&corrected)).expect("the corrected rename");

    assert_eq!(versions(&report), ["3"]);
    assert_two_bytes(h, 2, "label");
}
