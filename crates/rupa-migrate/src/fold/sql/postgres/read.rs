//! Which statement comes, by its leading keywords.

use sqlparser::tokenizer::Token;

use super::indexes::Uniqueness;
use crate::ObjectKind;
use crate::fold::sql::change::Change;
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::lifetime::Lifetime;
use crate::fold::sql::named::Existing;
use crate::fold::sql::statement::Statement;

/// The setting that says which schema a name without one is in.
const SEARCH_PATH: &str = "search_path";

/// Statements that change rows, rights or settings, but no schema.
const SKIPPED: [&str; 24] = [
    "ANALYZE",
    "CHECKPOINT",
    "CLOSE",
    "CLUSTER",
    "DEALLOCATE",
    "FETCH",
    "GRANT",
    "LOCK",
    "MOVE",
    "NOTIFY",
    "PREPARE",
    "REASSIGN",
    "REFRESH",
    "REINDEX",
    "RESET",
    "REVOKE",
    "SECURITY",
    "SHOW",
    "TRUNCATE",
    "VACUUM",
    "ABORT",
    "LOAD",
    "LISTEN",
    "UNLISTEN",
];

/// What a schema doesn't hold and no expression of a table names, by the
/// first word of its kind.
const OTHER_KINDS: [&str; 19] = [
    "ACCESS",
    "CONVERSION",
    "DATABASE",
    "DEFAULT",
    "EVENT",
    "GROUP",
    "LANGUAGE",
    "LARGE",
    "POLICY",
    "PUBLICATION",
    "ROLE",
    "RULE",
    "SERVER",
    "STATISTICS",
    "SUBSCRIPTION",
    "SYSTEM",
    "TABLESPACE",
    "TRANSFORM",
    "USER",
];

/// What an expression, a type or a column can name, so that `CASCADE` may
/// reach a table, and whose names aren't plain ones.
const OPERATOR_KINDS: [&str; 5] = ["CAST", "COLLATION", "OPERATOR", "TEXT", "FOREIGN"];

/// Kinds that what a schema holds, or a function its expressions call, can
/// depend on.
const REACHING: [&str; 4] = ["ACCESS", "LANGUAGE", "PROCEDURAL", "TRANSFORM"];

/// Kinds made with functions, which take them along, that a query or an
/// expression can use without their name.
const RESTING: [&str; 5] = ["ACCESS", "CAST", "OPERATOR", "TEXT", "TRANSFORM"];

/// What `statement` changes.
pub(in crate::fold::sql) fn read(statement: &Statement<'_>) -> Change {
    let cursor = Cursor::new(statement);
    let routine = ["FUNCTION", "PROCEDURE", "ROUTINE"];
    let mut after = cursor;

    after.eat_any(&["CREATE", "ALTER"]);
    after.eat(&["OR", "REPLACE"]);

    if !(cursor.is_any(&["CREATE", "ALTER"]) && after.is_any(&routine))
        && statement.mentions(SEARCH_PATH)
        && !cursor.is_any(&["COMMENT", "INSERT", "UPDATE", "DELETE"])
    {
        return Change::SearchPath;
    }

    cursor.statement().unwrap_or(Change::Unreadable)
}

impl Cursor<'_> {
    pub(super) fn statement(mut self) -> Read<Change> {
        if self.starts_query() {
            return self.query();
        }

        if self.eat(&["DECLARE"]) {
            while !self.is_done() && !self.eat(&["FOR"]) {
                self.next()?;
            }

            return self.query();
        }

        if self.eat(&["COPY"]) {
            return if self.peek() == Some(&Token::LParen) {
                self.parens()?.query()
            } else {
                Ok(Change::Nothing)
            };
        }

        if self.eat(&["CREATE"]) {
            return self.create();
        }

        if self.eat(&["ALTER"]) {
            return self.alter();
        }

        if self.eat(&["DROP"]) {
            return self.drop_kind();
        }

        if self.eat(&["COMMENT", "ON"]) {
            return self.comment();
        }

        if self.eat(&["SET"]) {
            self.eat_any(&["LOCAL", "SESSION"]);

            return Ok(if self.is_any(&["ROLE", "SESSION", "SCHEMA"]) {
                Change::SearchPath
            } else {
                Change::Nothing
            });
        }

        if self.eat(&["EXPLAIN"]) {
            return self.explain();
        }

        if self.is_any(&SKIPPED) {
            Ok(Change::Nothing)
        } else {
            Err(Unread)
        }
    }

    fn create(mut self) -> Read<Change> {
        let replaced = self.or_replace();

        if self.eat(&["UNIQUE", "INDEX"]) {
            return self.create_index(Uniqueness::Unique);
        }

        self.eat_any(&["GLOBAL", "LOCAL"]);

        let lifetime = if self.eat_any(&["TEMP", "TEMPORARY"]) {
            Lifetime::Temporary
        } else {
            Lifetime::Permanent
        };

        self.eat(&["UNLOGGED"]);

        if self.eat(&["TABLE"]) {
            return self.create_table(lifetime);
        }

        if self.eat(&["INDEX"]) {
            return self.create_index(Uniqueness::Plain);
        }

        if self.eat(&["TYPE"]) {
            return self.create_type();
        }

        if self.eat(&["DOMAIN"]) {
            return self.create_domain();
        }

        if self.eat(&["RECURSIVE", "VIEW"]) || self.eat(&["VIEW"]) {
            return self.create_view(ObjectKind::View, lifetime, replaced);
        }

        if self.eat(&["MATERIALIZED", "VIEW"]) {
            return self.create_view(ObjectKind::MaterializedView, lifetime, replaced);
        }

        if self.eat(&["SEQUENCE"]) {
            return self.create_sequence(lifetime);
        }

        if self.eat(&["SCHEMA"]) {
            return self.create_schema();
        }

        if self.eat(&["EXTENSION"]) {
            return self.create_extension();
        }

        if let Some(kind) = self.routine_kind() {
            return self.create_routine(kind, replaced);
        }

        if self.eat(&["CONSTRAINT", "TRIGGER"]) || self.eat(&["TRIGGER"]) {
            return self.create_trigger(replaced);
        }

        self.eat_any(&["TRUSTED", "PROCEDURAL"]);

        if self.is(&["LANGUAGE"]) {
            return self.create_language(match replaced {
                Existing::Replace => Existing::Keep,
                own => own,
            });
        }

        let known = self.is_other_kind()?;

        if self.is_any(&RESTING) {
            Ok(Change::CreateResting(self.words()))
        } else if known {
            Ok(Change::Nothing)
        } else {
            Err(Unread)
        }
    }

    fn alter(mut self) -> Read<Change> {
        if self.eat(&["TABLE"]) {
            if self.is(&["ALL", "IN"]) {
                return Ok(Change::Nothing);
            }

            return self.alter_table();
        }

        if self.eat(&["INDEX"]) {
            return self.alter_index();
        }

        if self.eat(&["TYPE"]) {
            return self.alter_type();
        }

        if self.eat(&["DOMAIN"]) {
            return self.alter_domain();
        }

        if let Some(kind) = self.relation_kind() {
            return self.alter_relation(kind);
        }

        if let Some(kind) = self.routine_kind() {
            return self.alter_routine(kind);
        }

        if self.eat(&["TRIGGER"]) {
            return self.alter_trigger();
        }

        if self.eat(&["SCHEMA"]) {
            return self.alter_schema();
        }

        if self.eat(&["EXTENSION"]) {
            return self.alter_extension();
        }

        self.other()
    }

    fn drop_kind(mut self) -> Read<Change> {
        if self.eat(&["TABLE"]) {
            return Ok(Change::DropTables(self.drop()?));
        }

        if self.eat(&["INDEX"]) {
            self.eat(&["CONCURRENTLY"]);

            return Ok(Change::DropIndexes(self.drop()?));
        }

        if self.eat(&["TYPE"]) || self.eat(&["DOMAIN"]) {
            return Ok(Change::DropTypes(self.drop()?));
        }

        if let Some(kind) = self.relation_kind() {
            return self.drop_objects(kind);
        }

        if self.eat(&["SCHEMA"]) {
            return self.drop_objects(ObjectKind::Schema);
        }

        if self.eat(&["EXTENSION"]) {
            return self.drop_extension();
        }

        if let Some(kind) = self.routine_kind() {
            return self.drop_routines(kind);
        }

        if self.eat(&["TRIGGER"]) {
            return self.drop_trigger();
        }

        let reaching = self.is_any(&REACHING) || self.is_any(&OPERATOR_KINDS);

        if reaching && self.ends(&["CASCADE"]) {
            return Err(Unread);
        }

        self.other()
    }

    /// Passes the word for a kind of view or for a sequence, if one comes next.
    fn relation_kind(&mut self) -> Option<ObjectKind> {
        if self.eat(&["VIEW"]) {
            Some(ObjectKind::View)
        } else if self.eat(&["MATERIALIZED", "VIEW"]) {
            Some(ObjectKind::MaterializedView)
        } else if self.eat(&["SEQUENCE"]) {
            Some(ObjectKind::Sequence)
        } else {
            None
        }
    }

    /// Whether a kind of thing that a schema doesn't hold comes next. A
    /// foreign table is a table, which isn't read.
    fn is_other_kind(&self) -> Read<bool> {
        if self.is(&["FOREIGN", "TABLE"]) {
            return Err(Unread);
        }

        Ok(self.is_any(&OTHER_KINDS) || self.is_any(&OPERATOR_KINDS))
    }

    /// What follows `ALTER` or `DROP` for the rest of what a schema doesn't
    /// hold.
    fn other(self) -> Read<Change> {
        let known = self.is_other_kind()? || self.is_any(&["PROCEDURAL"]);

        if known {
            Ok(Change::Nothing)
        } else {
            Err(Unread)
        }
    }
}
