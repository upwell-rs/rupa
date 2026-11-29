use super::action::*;
use super::{authorize, contended, references_reserved};

#[test]
fn trigger_and_view_bodies_naming_reserved_objects_are_found_in_any_quoting() {
    let reserved = [
        "CREATE TRIGGER tg AFTER INSERT ON users BEGIN UPDATE _rupa_migrations SET owner = NULL; END",
        "CREATE TRIGGER tg AFTER INSERT ON users BEGIN DELETE FROM \"_RUPA_migrations\"; END",
        "CREATE TRIGGER tg AFTER INSERT ON users BEGIN DELETE FROM [_rupa_migrations]; END",
        "CREATE TRIGGER tg AFTER INSERT ON users BEGIN DELETE FROM `_rupa_migrations`; END",
        "CREATE TRIGGER tg AFTER INSERT ON users BEGIN UPDATE '_rupa_migrations' SET owner = NULL; END",
        "CREATE VIEW v AS SELECT * FROM main._rupa_migrations",
        "CREATE VIEW v AS SELECT 'unterminated",
    ];
    let user = [
        "CREATE TRIGGER tg AFTER INSERT ON users BEGIN UPDATE users SET note = 'rupa_'; END",
        "CREATE VIEW v AS SELECT id AS app_rupa_id FROM \"users\"",
    ];

    for definition in reserved {
        assert!(references_reserved(definition), "{definition}");
    }
    for definition in user {
        assert!(!references_reserved(definition), "{definition}");
    }
}

#[test]
fn user_objects_in_main_are_allowed() {
    assert!(authorize(CREATE_TABLE, Some("notes"), None, Some("main")));
    assert!(authorize(READ, Some("notes"), Some("title"), Some("main")));
    assert!(authorize(
        CREATE_INDEX,
        Some("notes_title"),
        Some("notes"),
        Some("main")
    ));
    assert!(authorize(FUNCTION, None, Some("lower"), None));
    assert!(authorize(SELECT, None, None, None));
}

#[test]
fn reserved_objects_are_refused_in_any_case() {
    assert!(!authorize(
        INSERT,
        Some("_rupa_migrations"),
        None,
        Some("main")
    ));
    assert!(!authorize(
        READ,
        Some("_RUPA_Migrations"),
        Some("owner"),
        Some("main")
    ));
    assert!(!authorize(
        CREATE_INDEX,
        Some("notes_title"),
        Some("_rupa_migrations"),
        Some("main")
    ));
    assert!(!authorize(
        CREATE_TRIGGER,
        Some("_rupa_trigger"),
        Some("notes"),
        Some("main")
    ));
    assert!(!authorize(
        ALTER_TABLE,
        Some("main"),
        Some("_rupa_migrations"),
        None
    ));
}

#[test]
fn alter_table_names_its_database_first_and_a_dropped_column_last() {
    assert!(authorize(ALTER_TABLE, Some("main"), Some("notes"), None));
    assert!(
        authorize(ALTER_TABLE, Some("main"), Some("notes"), Some("slug")),
        "DROP COLUMN passes the column where other actions pass the database"
    );
    assert!(!authorize(ALTER_TABLE, Some("temp"), Some("notes"), None));
    assert!(!authorize(
        ALTER_TABLE,
        Some("aux"),
        Some("notes"),
        Some("main")
    ));
}

#[test]
fn other_databases_control_and_extensions_are_refused() {
    const TRANSACTION: i32 = 22;
    const ATTACH: i32 = 24;
    const PRAGMA: i32 = 19;

    assert!(!authorize(CREATE_TABLE, Some("notes"), None, Some("aux")));
    assert!(!authorize(CREATE_TABLE, Some("notes"), None, Some("temp")));
    assert!(authorize(
        READ,
        Some("sqlite_temp_master"),
        Some("sql"),
        Some("temp")
    ));
    assert!(!authorize(TRANSACTION, Some("COMMIT"), None, None));
    assert!(!authorize(ATTACH, Some("other.db"), None, None));
    assert!(!authorize(PRAGMA, Some("writable_schema"), Some("1"), None));
    assert!(!authorize(FUNCTION, None, Some("LOAD_EXTENSION"), None));
}

#[test]
fn only_a_quick_check_of_one_user_table_in_main_is_an_allowed_pragma() {
    const PRAGMA: i32 = 19;
    let check = |table, database| authorize(PRAGMA, Some("quick_check"), table, database);

    assert!(check(Some("credentials"), Some("main")));
    assert!(authorize(
        PRAGMA,
        Some("QUICK_CHECK"),
        Some("credentials"),
        Some("main")
    ));

    assert!(
        !check(None, Some("main")),
        "the bare form checks everything"
    );
    assert!(!check(None, None));
    let limits = [
        "1", "10", "+1", "-1", " 1", " 12 ", "0x10", "0x1A", "123", "1.5", "1e0", "1e5", "-1.5",
        ".5", "-.5", "1_000",
    ];
    for limit in limits {
        assert!(
            !check(Some(limit), Some("main")),
            "{limit:?} may be an error limit"
        );
    }
    for table in ["1abc", "12 b", "0xyz"] {
        assert!(
            !check(Some(table), Some("main")),
            "{table:?} starts like a number, which some SQLite versions read as a limit"
        );
    }
    for table in ["+", "-a", "a1", "a.b"] {
        assert!(
            check(Some(table), Some("main")),
            "{table:?} is a table name"
        );
    }
    assert!(!check(Some("credentials"), None), "an unnamed database");
    assert!(!check(Some("1"), None), "pragma_quick_check(1)");
    assert!(!check(Some("_rupa_migrations"), Some("main")));
    assert!(!check(Some("_RUPA_MIGRATIONS"), Some("main")));
    assert!(!check(Some("credentials"), Some("temp")));
    assert!(!check(Some("credentials"), Some("aux")));
    assert!(!authorize(
        PRAGMA,
        Some("integrity_check"),
        Some("credentials"),
        Some("main")
    ));
}

#[test]
fn busy_and_locked_codes_in_any_extended_form_are_contention() {
    let contention = ["5", "261", "517", "773", "6", "262", "518"];
    let other = ["1", "8", "19", "2067", "busy", ""];

    for code in contention {
        assert!(contended(Some(code)), "{code}");
    }

    for code in other {
        assert!(!contended(Some(code)), "{code}");
    }

    assert!(!contended(None));
}
