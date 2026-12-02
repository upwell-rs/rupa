//! Scripts that only split correctly with a lexer: semicolons inside every
//! kind of quote and comment, and routine bodies between `DELIMITER` lines.
//! A driver runs the script through its own `script` method, after its
//! dialect's DDL, then calls the check.

use rupa::asynchronous::Executor;
use rupa::prelude::*;
use rupa::sql::script::SplitError;

use crate::Note;

/// A MySQL script for the `conformance` database [`MYSQL_DDL`](crate::MYSQL_DDL)
/// creates. Its notes' titles are [`SCRIPT_TITLES`].
pub const MYSQL_SCRIPT: &str = r#"
INSERT INTO conformance.notes (id, title, pinned) VALUES (1, 'a;b', FALSE); -- a ; comment
INSERT INTO conformance.notes (id, title, pinned) VALUES (2, "c;""d", FALSE); # another ; comment
/* a ; block */ INSERT INTO conformance.notes (`id`, title, pinned) SELECT 3 AS `x;y`, 'e'';f', FALSE;
DELIMITER $$
CREATE PROCEDURE conformance.add_note(n BIGINT)
BEGIN
    INSERT INTO conformance.notes (id, title, pinned) VALUES (n, 'g;h', FALSE);
    UPDATE conformance.notes SET title = CONCAT(title, ';') WHERE id = n;
END$$
CREATE TRIGGER conformance.mark_note BEFORE INSERT ON conformance.notes FOR EACH ROW
BEGIN
    IF NEW.id = 6 THEN
        SET NEW.title = 'k;l';
    END IF;
END$$
DELIMITER ;
CALL conformance.add_note(4);
/*!50003 INSERT INTO conformance.notes (id, title, pinned) VALUES (5, 'i;j', FALSE) */;
INSERT INTO conformance.notes (id, title, pinned) VALUES (6, 'replaced', TRUE);
-- trailing comment ;
"#;

/// MySQL scripts a driver must refuse whole, with the refusal, after
/// [`MYSQL_SCRIPT`]: each would insert a note before the part that cannot
/// be split, so [`check_script`] still passing shows nothing was sent.
pub const REFUSED_MYSQL_SCRIPTS: [(&str, SplitError); 4] = [
    (
        "INSERT INTO conformance.notes (id, title, pinned) VALUES (7, 'x', FALSE);\nCREATE PROCEDURE conformance.p() BEGIN SELECT 1; END",
        SplitError::CompoundStatement(123),
    ),
    (
        "INSERT INTO conformance.notes (id, title, pinned) VALUES (7, 'C:\\', FALSE); SELECT 1",
        SplitError::AmbiguousEscape(61),
    ),
    (
        "INSERT INTO conformance.notes (id, title, pinned) VALUES (7, 'x', FALSE); SELECT 'oops",
        SplitError::Unterminated(81),
    ),
    (
        "INSERT INTO conformance.notes (id, title, pinned) VALUES (7, 'x', FALSE);\nDELIMITER",
        SplitError::Delimiter(74),
    ),
];

/// The titles of the notes the scripts leave, by id.
pub const SCRIPT_TITLES: [&str; 6] = ["a;b", "c;\"d", "e';f", "g;h;", "i;j", "k;l"];

/// Asserts that the notes the script left have [`SCRIPT_TITLES`].
pub async fn check_script<E: Executor>(e: &E) {
    let notes = select::<Note>()
        .order_by(Note::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("notes the script inserted");
    let titles: Vec<&str> = notes.iter().map(|note| note.title.as_str()).collect();

    assert_eq!(titles, SCRIPT_TITLES);
}
