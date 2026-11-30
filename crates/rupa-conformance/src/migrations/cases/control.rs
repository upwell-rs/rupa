use rupa::DialectId;
use rupa::migrate::{Error, RunError, ScriptError, ScriptRule, ValidationError};

use super::support::{dialect, policy, script, transactional};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{RawCommit, ReservedSchema};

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

pub(super) fn case_renaming_into_reserved_names_cannot_commit<H: Harness>(h: &mut H) {
    let entries = [script::<H>(
        "1",
        "CREATE TABLE notes(id INTEGER); ALTER TABLE notes RENAME TO _rupa_hidden;",
    )];

    assert!(wait!(h, h.connect().apply(&catalog(&entries))).is_err());
    assert!(!h.table_exists("notes"));
    assert!(!h.table_exists("_rupa_hidden"));
}
