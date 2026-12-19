use rupa::migrate::{Planned, Policy};
use rupa::{DialectId, Execute as _, raw};

use super::support::{dialect, mysql_checks, policy, supports, transactional};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{
    Plans, change_and_remove_vault_comments, comment_more_vaults, create_commented_vaults,
    planned_with,
};

/// A text literal, or `NULL` for no text.
fn literal(text: Option<&str>) -> String {
    text.map_or_else(
        || "NULL".to_owned(),
        |text| format!("'{}'", text.replace('\'', "''")),
    )
}

/// Whether the catalog holds `comment` for `table`, none meaning no comment.
/// MySQL stores no comment as the empty text.
pub(super) fn has_table_comment<H: Harness>(h: &H, table: &str, comment: Option<&str>) -> bool {
    let sql = match dialect(h) {
        DialectId::MySql => format!(
            "SELECT count(*) FROM information_schema.tables WHERE table_schema = DATABASE() AND table_name = '{table}' AND table_comment = {}",
            literal(Some(comment.unwrap_or_default())),
        ),
        _ => format!(
            "SELECT count(*) FROM (SELECT obj_description('public.{table}'::regclass, 'pg_class') AS stored) AS found WHERE stored IS NOT DISTINCT FROM {}",
            literal(comment),
        ),
    };

    h.count(&sql) == 1
}

/// Whether the catalog holds `comment` for `column` of `table`.
pub(super) fn has_column_comment<H: Harness>(
    h: &H,
    table: &str,
    column: &str,
    comment: Option<&str>,
) -> bool {
    let sql = match dialect(h) {
        DialectId::MySql => format!(
            "SELECT count(*) FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = '{table}' AND column_name = '{column}' AND column_comment = {}",
            literal(Some(comment.unwrap_or_default())),
        ),
        _ => format!(
            "SELECT count(*) FROM (SELECT col_description('public.{table}'::regclass, (SELECT attnum FROM pg_attribute WHERE attrelid = 'public.{table}'::regclass AND attname = '{column}')) AS stored) AS found WHERE stored IS NOT DISTINCT FROM {}",
            literal(comment),
        ),
    };

    h.count(&sql) == 1
}

/// Whether a column accepts `NULL`, as MySQL reports it.
#[derive(Clone, Copy)]
enum Nullability {
    /// `is_nullable` is `YES`.
    Nullable,
    /// `is_nullable` is `NO`.
    NotNull,
}

/// Whether `column` of `vaults` has the type, nullability and default the
/// plans declare, as MySQL reports them. No `default` means the column has
/// none.
fn mysql_column_is<H: Harness>(
    h: &H,
    column: &str,
    ty: &str,
    nullability: Nullability,
    default: Option<&str>,
) -> bool {
    h.count(&format!(
        "SELECT count(*) FROM information_schema.columns WHERE table_schema = DATABASE() AND table_name = 'vaults' AND column_name = '{column}' AND column_type = '{ty}' AND is_nullable = '{}' AND column_default <=> {}",
        match nullability {
            Nullability::Nullable => "YES",
            Nullability::NotNull => "NO",
        },
        literal(default),
    )) == 1
}

/// The unique indexes MySQL holds on `vaults`, apart from the primary key.
fn mysql_unique_indexes<H: Harness>(h: &H) -> i64 {
    h.count(
        "SELECT count(DISTINCT index_name) FROM information_schema.statistics WHERE table_schema = DATABASE() AND table_name = 'vaults' AND non_unique = 0 AND index_name <> 'PRIMARY'",
    )
}

/// Inserts a vault with `token` on its own connection, and whether the
/// database accepted it.
fn open<H: Harness>(h: &H, token: Vec<u8>) -> bool {
    let session = h.connect();

    wait!(
        h,
        raw()
            .sql("INSERT INTO vaults (token) VALUES (")
            .bind(token)
            .sql(")")
            .affected()
            .execute(&session)
    )
    .is_ok()
}

/// Asserts that the token column still holds one unique index and one length
/// check, by what they refuse.
fn assert_token_constraints<H: Harness>(h: &H, fresh: u8, taken: Option<u8>) {
    if dialect(h) == DialectId::MySql {
        assert_eq!(mysql_unique_indexes(h), 1, "one unique index remains");
        assert_eq!(mysql_checks(h, "vaults"), 1, "one length check remains");
    }

    assert!(open(h, vec![fresh; 16]), "a sixteen-byte token fits");
    assert!(!open(h, vec![fresh; 16]), "the token is unique");

    if let Some(taken) = taken {
        assert!(!open(h, vec![taken; 16]), "an earlier token is taken");
    }

    assert!(!open(h, vec![fresh; 15]), "fifteen bytes are too few");
    assert!(!open(h, vec![fresh; 17]), "seventeen bytes are too many");
}

fn assert_comments<H: Harness>(
    h: &H,
    vaults: Option<&str>,
    logs: Option<&str>,
    token: Option<&str>,
    label: Option<&str>,
    event: Option<&str>,
) {
    assert!(has_table_comment(h, "vaults", vaults), "vaults: {vaults:?}");
    assert!(
        has_table_comment(h, "vault_logs", logs),
        "vault_logs: {logs:?}"
    );
    assert!(
        has_column_comment(h, "vaults", "token", token),
        "token: {token:?}"
    );
    assert!(
        has_column_comment(h, "vaults", "label", label),
        "label: {label:?}"
    );
    assert!(
        has_column_comment(h, "vault_logs", "event", event),
        "event: {event:?}"
    );
}

/// Commented tables are created, a commented column is added, and comments
/// are changed and removed under `policy`, and the catalogs of PostgreSQL and
/// MySQL say so after each step. SQLite applies the same plans and stores
/// nothing, its last one a script of only an SQL comment. On MySQL the
/// restated column keeps its type, nullability and default, and the vault
/// keeps one unique index and one length check, here and by what the table
/// refuses. The three versions end up recorded as applied.
fn comments_are_stored_changed_and_removed<H: Harness>(h: &H, policy: Policy) {
    let entries = [
        Planned(Plans(planned_with("1", policy), create_commented_vaults)),
        Planned(Plans(planned_with("2", policy), comment_more_vaults)),
        Planned(Plans(
            planned_with("3", policy),
            change_and_remove_vault_comments,
        )),
    ];
    let dialect = dialect(h);
    let stores = dialect != DialectId::Sqlite;
    let is_mysql = dialect == DialectId::MySql;

    wait!(h, h.connect().apply(&catalog(&entries[..1]))).expect("commented tables apply");

    if stores {
        assert_comments(
            h,
            Some("Locked vaults, one per owner"),
            Some("What happened to a vault"),
            Some("The vault's token"),
            Some("Shown to the owner"),
            Some("The event's name"),
        );
    }

    assert!(h.table_exists("vaults") && h.table_exists("vault_logs"));
    assert_token_constraints(h, 1, None);

    wait!(h, h.connect().apply(&catalog(&entries[..2]))).expect("comments are added and changed");

    if stores {
        assert_comments(
            h,
            Some("Vaults and their tokens"),
            None,
            Some("The token that opens it"),
            Some("Shown to the owner"),
            Some("The event's name"),
        );
        assert!(has_column_comment(
            h,
            "vaults",
            "opened_at",
            Some("When it was last opened")
        ));
    }

    if is_mysql {
        assert!(mysql_column_is(
            h,
            "token",
            "varbinary(16)",
            Nullability::NotNull,
            None
        ));
        assert!(mysql_column_is(
            h,
            "label",
            "varchar(40)",
            Nullability::NotNull,
            Some("none")
        ));
        assert!(mysql_column_is(
            h,
            "opened_at",
            "datetime(6)",
            Nullability::Nullable,
            None
        ));
    }

    assert_token_constraints(h, 2, Some(1));

    wait!(h, h.connect().apply(&catalog(&entries))).expect("comments are changed and removed");

    if stores {
        assert_comments(
            h,
            None,
            Some("Vault history"),
            None,
            Some("Shown on the lid"),
            Some("The event's name"),
        );
    }

    if is_mysql {
        assert!(mysql_column_is(
            h,
            "token",
            "varbinary(16)",
            Nullability::NotNull,
            None
        ));
        assert!(mysql_column_is(
            h,
            "label",
            "varchar(40)",
            Nullability::NotNull,
            Some("none")
        ));
    }

    assert_token_constraints(h, 3, Some(2));

    assert_eq!(
        h.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'up' AND status = 'applied'"),
        3
    );
}

/// The steps under the session's first policy.
pub(super) fn case_comments_are_stored_changed_and_removed<H: Harness>(h: &mut H) {
    comments_are_stored_changed_and_removed(h, policy::<H>());
}

/// The same steps with each statement sent on its own, outside a
/// transaction, on an engine that runs both policies.
pub(super) fn case_comments_are_stored_changed_and_removed_nontransactionally<H: Harness>(
    h: &mut H,
) {
    if !supports::<H>(Policy::NonTransactional) || !transactional::<H>() {
        return;
    }

    comments_are_stored_changed_and_removed(h, Policy::NonTransactional);
}
