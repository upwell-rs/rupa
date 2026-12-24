use std::time::Duration;

use rupa::DialectId;
use rupa::migrate::{
    Adoption, Error, Policy, Recovery, RecoveryAction, RevertTarget, RunError, ScriptError,
    ScriptRule, ValidationError,
};

use super::support::{
    CATALOG_PROBE, assert_no_planted_operator_ran, dialect, plant_operators, planted_calls, policy,
    script, through, transactional, undoable, version,
};
use super::{Adopt, Apply, Harness, Inspect, Recover, Revert, Session, catalog, versions};
use crate::migrations::fixture::{RawCommit, ReservedSchema, with_policy};

const SHARED: [&str; 6] = [
    "CREATE TABLE marker(id INTEGER); COMMIT;",
    "CREATE TABLE marker(id INTEGER); ROLLBACK;",
    "CREATE TABLE marker(id INTEGER); SAVEPOINT escape;",
    "CREATE TABLE marker(id INTEGER); DELETE FROM _rupa_migrations;",
    "CREATE TABLE marker(id INTEGER); DELETE FROM _RUPA_MIGRATION_ATTEMPTS;",
    "CREATE TABLE marker(id INTEGER); SELECT * FROM _rupa_migrations;",
];

pub(super) fn case_scripts_cannot_escape_the_runner<H: Harness>(h: &mut H) {
    let scripts = SHARED.iter().chain(h.forbidden_scripts());

    for sql in scripts {
        let entries = [script::<H>("1", sql)];

        let mut session = h.connect();

        assert!(
            wait!(h, session.apply(&catalog(&entries))).is_err(),
            "{sql}"
        );
        assert!(
            wait!(h, session.history())
                .expect("no committed body")
                .is_empty(),
            "{sql}"
        );
        assert!(!h.table_exists("marker"), "{sql}");
    }
}

/// Transactional only: under autocommit the body's first statement commits
/// before the refused raw `COMMIT`, as intended.
pub(super) fn case_raw_queries_cannot_escape_the_runner<H: Harness>(h: &mut H) {
    if !transactional::<H>() {
        return;
    }

    let entries = [RawCommit];

    let mut session = h.connect();

    assert!(wait!(h, session.apply(&catalog(&entries))).is_err());
    assert!(
        wait!(h, session.history())
            .expect("empty history")
            .is_empty()
    );
    assert!(!h.table_exists("marker"));
}

/// Semicolons inside strings, comments and routine bodies stay in their
/// statement on every engine: a trigger appends `;x` to each inserted title.
pub(super) fn case_quoted_semicolons_and_routine_bodies_stay_in_their_statement<H: Harness>(
    h: &mut H,
) {
    let sql = match dialect(h) {
        DialectId::Postgres => ROUTINES_POSTGRES,
        DialectId::MySql => ROUTINES_MYSQL,
        DialectId::Sqlite => ROUTINES_SQLITE,
        _ => return,
    };
    let entries = [script::<H>("1", sql)];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("the script splits as written");

    assert_eq!(
        h.count("SELECT count(*) FROM notes WHERE title IN ('a;b;x', 'c;''d;x', 'p;q;x')"),
        3
    );
}

/// PostgreSQL only: a `DO` body can turn `standard_conforming_strings` off
/// for the session, while the script grammar reads every `'…'` literal as a
/// standard string. The next script reads the setting again and is refused,
/// with the error a session that starts with the setting off gets, before it
/// is split or sent. PostgreSQL 19 refuses the setting itself.
pub(super) fn case_a_script_after_legacy_strings_is_refused<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        return;
    }

    let server = h.count("SELECT pg_catalog.current_setting('server_version_num')::int8");
    let major = u32::try_from(server / 10_000).expect("a server major");
    let entries = [
        script::<H>(
            "1",
            "DO $$ BEGIN PERFORM pg_catalog.set_config('standard_conforming_strings', 'off', false); END $$;",
        ),
        script::<H>("2", "CREATE TABLE after_legacy (id INTEGER);"),
    ];

    let mut session = h.connect();
    let result = wait!(h, session.apply(&catalog(&entries)));

    if !crate::images::requires_before(
        "case_a_script_after_legacy_strings_is_refused",
        (major, 0),
        (19, 0),
        "PostgreSQL 19 refuses standard_conforming_strings = off itself",
    ) {
        assert!(
            matches!(
                &result,
                Err(RunError::Migration { version, source: Error::Database(_), .. })
                    if version.to_string() == "1"
            ),
            "the server refuses the legacy setting: {result:?}"
        );

        return;
    }

    match &result {
        Err(RunError::Migration {
            version,
            source: Error::History(message),
            ..
        }) => {
            assert_eq!(version.to_string(), "2");
            assert!(
                message.contains("standard_conforming_strings = on"),
                "the session start's refusal: {message}"
            );
        }
        other => panic!("the script after the DO body must be refused: {other:?}"),
    }

    assert!(
        !h.table_exists("after_legacy"),
        "the refused script was not sent"
    );
    assert_eq!(
        result.as_ref().err().map(|failed| failed.applied().len()),
        Some(1),
        "only the DO body is applied"
    );
}

/// PostgreSQL only: a nontransactional script sends its statements one at a
/// time, all split under standard strings, so a `DO` body in it that turns
/// `standard_conforming_strings` off would leave the server reading the next
/// statement differently. The session reads the setting again before each
/// later statement and stops there, with the session start's error; the
/// attempt is uncertain, since the `DO` body ran. PostgreSQL 19 refuses the
/// setting itself.
pub(super) fn case_a_statement_after_legacy_strings_in_one_script_is_refused<H: Harness>(
    h: &mut H,
) {
    if dialect(h) != DialectId::Postgres {
        return;
    }

    let server = h.count("SELECT pg_catalog.current_setting('server_version_num')::int8");
    let major = u32::try_from(server / 10_000).expect("a server major");
    let entries = [with_policy(
        "1",
        "DO $$ BEGIN PERFORM pg_catalog.set_config('standard_conforming_strings', 'off', false); END $$;
         CREATE TABLE after_legacy_statement (id INTEGER);",
        Policy::NonTransactional,
    )];

    let mut session = h.connect();
    let result = wait!(h, session.apply(&catalog(&entries)));

    if !crate::images::requires_before(
        "case_a_statement_after_legacy_strings_in_one_script_is_refused",
        (major, 0),
        (19, 0),
        "PostgreSQL 19 refuses standard_conforming_strings = off itself",
    ) {
        assert!(
            matches!(
                &result,
                Err(RunError::Migration { version, source: Error::Database(_), .. })
                    if version.to_string() == "1"
            ),
            "the server refuses the legacy setting: {result:?}"
        );

        return;
    }

    match &result {
        Err(RunError::Migration {
            version,
            source: Error::History(message),
            cleanup,
            ..
        }) => {
            assert_eq!(version.to_string(), "1");
            assert!(
                message.contains("standard_conforming_strings = on"),
                "the session start's refusal: {message}"
            );
            assert!(
                matches!(cleanup.as_slice(), [Error::Uncertain(_)]),
                "the DO body ran, so the attempt is unresolved: {cleanup:?}"
            );
        }
        other => panic!("the statement after the DO body must be refused: {other:?}"),
    }

    assert!(
        !h.table_exists("after_legacy_statement"),
        "the refused statement was not sent"
    );
}

const ROUTINES_POSTGRES: &str = "
CREATE TABLE notes (id INTEGER PRIMARY KEY, title VARCHAR(64) NOT NULL); -- a ; comment
CREATE FUNCTION notes_mark() RETURNS trigger LANGUAGE plpgsql
    AS $body$ BEGIN NEW.title := NEW.title || ';x'; RETURN NEW; END $body$;
CREATE TRIGGER notes_mark BEFORE INSERT ON notes FOR EACH ROW EXECUTE FUNCTION notes_mark();
CREATE PROCEDURE add_note(n INTEGER) LANGUAGE sql
    AS 'INSERT INTO notes (id, title) VALUES (n, ''p;q'')';
INSERT INTO notes (id, title) VALUES (1, 'a;b');
/* ; /* nested ; */ */ INSERT INTO notes (id, title) VALUES (2, E'c;\\'d');
CALL add_note(3);
";

const ROUTINES_MYSQL: &str = "
CREATE TABLE notes (id INTEGER PRIMARY KEY, title VARCHAR(64) NOT NULL); -- a ; comment
CREATE TRIGGER notes_mark BEFORE INSERT ON notes FOR EACH ROW SET NEW.title = CONCAT(NEW.title, ';x');
CREATE PROCEDURE add_note(n INTEGER) INSERT INTO notes (id, title) VALUES (n, 'p;q');
INSERT INTO `notes` (id, title) VALUES (1, 'a;b'); # a ; comment
/* ; */ INSERT INTO notes (id, title) VALUES (2, \"c;'d\");
CALL add_note(3);
";

const ROUTINES_SQLITE: &str = "
CREATE TABLE notes (id INTEGER PRIMARY KEY, title VARCHAR(64) NOT NULL); -- a ; comment
CREATE TRIGGER notes_mark AFTER INSERT ON notes
    BEGIN UPDATE notes SET title = title || ';x' WHERE id = NEW.id; END;
INSERT INTO notes (id, title) VALUES (1, 'a;b');
/* ; */ INSERT INTO notes (id, title) VALUES (2, 'c;''d');
INSERT INTO [notes] (id, title) VALUES (3, 'p;q');
";

/// `Context::schema` passes rendered SQL through the script grammar, so a
/// body cannot drop the journal through a schema operation on any engine.
pub(super) fn case_schema_operations_cannot_touch_reserved_tables<H: Harness>(h: &mut H) {
    let entries = [ReservedSchema(policy::<H>())];

    let mut session = h.connect();
    let result = wait!(h, session.apply(&catalog(&entries)));

    assert!(
        matches!(
            &result,
            Err(RunError::Migration {
                source: Error::Validation(ValidationError::Script(ScriptError::Forbidden {
                    rule: ScriptRule::ReservedName,
                    ..
                })),
                ..
            })
        ),
        "{result:?}"
    );
    assert!(h.table_exists("_rupa_migrations"));
    assert!(
        wait!(h, session.history())
            .expect("the journal is intact")
            .is_empty()
    );
}

/// PostgreSQL only: a body's `SET LOCAL search_path` lasts until the
/// attempt commits, so the runner's own ownership and integrity checks in
/// that transaction name every catalog relation and function through
/// `pg_catalog` and ignore a body's shadows of them.
pub(super) fn case_catalog_shadows_do_not_reach_runner_checks<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        return;
    }

    let entries = [script::<H>("1", CATALOG_SHADOWS)];

    let applied = wait!(h, h.connect().apply(&catalog(&entries)));
    let shadowed = applied.is_ok() && h.count("SELECT count(*) FROM shadowed") == 1;

    h.execute("DROP SCHEMA IF EXISTS shadow CASCADE");

    assert!(
        shadowed,
        "the runner's checks read the real pg_locks and pg_backend_pid: {applied:?}"
    );
}

const CATALOG_SHADOWS: &str = "
CREATE SCHEMA shadow;
CREATE VIEW shadow.pg_locks AS SELECT * FROM pg_catalog.pg_locks WHERE false;
CREATE FUNCTION shadow.pg_backend_pid() RETURNS integer LANGUAGE sql AS 'SELECT 0';
CREATE TABLE shadowed (id integer);
INSERT INTO shadowed VALUES (1);
SET LOCAL search_path = shadow, pg_catalog, public;
";

/// PostgreSQL only: no journal statement uses an operator another schema of
/// the search path declares for the types it compares or joins, whether a run
/// adopts, applies, fails, reverts, recovers or inspects.
pub(super) fn case_the_journal_runs_no_planted_operator<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        return;
    }

    let limit = Duration::from_secs(10);
    let entries = [
        script::<H>("1", "CREATE TABLE adopted (id INTEGER);"),
        undoable::<H>("2", "CREATE TABLE kept (id INTEGER);", "DROP TABLE kept;"),
        script::<H>("3", "INSERT INTO absent VALUES (1);"),
    ];
    let uncertain = [
        entries[0],
        entries[1],
        with_policy(
            "3",
            "CREATE TABLE partial (id INTEGER); INSERT INTO absent VALUES (1);",
            Policy::NonTransactional,
        ),
    ];
    let (entries, uncertain) = (catalog(&entries), catalog(&uncertain));

    plant_operators(h);

    wait!(
        h,
        entries.adopt(h.connect(), &Adoption::new(version("1"), "made by hand"))
    )
    .expect("the target is adopted");

    let bounded = h.bounded(limit, limit).unwrap_or_else(|| h.connect());
    let report = wait!(h, entries.apply_with(bounded, &through("2"))).expect("2 is applied");

    assert_eq!(versions(&report), ["2"]);

    wait!(
        h,
        entries.revert(h.connect(), RevertTarget::To(version("1")))
    )
    .expect("2 is reverted");

    assert!(matches!(
        wait!(h, entries.apply(h.connect())),
        Err(RunError::Migration { cleanup, .. }) if cleanup.is_empty()
    ));

    let attempt = match wait!(h, uncertain.apply(h.connect())) {
        Err(RunError::Migration { cleanup, .. }) => match cleanup.as_slice() {
            [Error::Uncertain(attempt)] => *attempt,
            other => panic!("the failed body is uncertain: {other:?}"),
        },
        other => panic!("the body fails: {other:?}"),
    };
    let restored = Recovery::new(RecoveryAction::Restored(attempt), "nothing is left of it");

    wait!(h, uncertain.recover(h.connect(), &restored)).expect("the attempt is restored");

    assert_eq!(
        planted_calls(h),
        0,
        "changing the journal ran a planted operator"
    );

    let status = wait!(h, entries.status(h.connect())).expect("the journal is inspected");

    assert_eq!(status.history.len(), 1);
    assert_no_planted_operator_ran(h, CATALOG_PROBE);
}

pub(super) fn case_renaming_into_reserved_names_cannot_commit<H: Harness>(h: &mut H) {
    let entries = [script::<H>(
        "1",
        "CREATE TABLE notes(id INTEGER); ALTER TABLE notes RENAME TO _rupa_hidden;",
    )];

    assert!(wait!(h, h.connect().apply(&catalog(&entries))).is_err());
    assert!(!h.table_exists("notes"));
    assert!(!h.table_exists("_rupa_hidden"));
}
