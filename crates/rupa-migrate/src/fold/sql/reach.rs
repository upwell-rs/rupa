//! How far into a statement an error may show it, by the keywords it starts
//! with.
//!
//! Every engine takes a password, a key or a setting without quotes in some
//! statements, and new versions add more of them. So only statements known to
//! have none are shown, and any other by nothing but the keywords it starts
//! with.
//!
//! On PostgreSQL also one that is shown closes before a list of options, whose
//! values can be bare words. What a function, a trigger or an extension is made
//! with can hold such values anywhere, so of those the name is shown too, but
//! nothing after it.

use rupa_sql::script::{Grammar, Token, TokenKind};

use crate::fold::expression::is_any_word;

/// The statements of one engine that are shown, by the words they start with.
#[derive(Debug, PartialEq, Eq)]
struct Words {
    /// Those on rows, which are shown.
    rows: &'static [&'static str],
    /// What may stand between one of [`VERBS`] and what it is on.
    modifiers: &'static [&'static str],
    /// What one of [`VERBS`] is on if the statement is shown, and what closes
    /// it.
    objects: &'static [(&'static str, Until)],
    /// What it is on if only its name is shown.
    named: &'static [&'static str],
    /// The keywords any other statement may start with, beside [`KEYWORDS`].
    keywords: &'static [&'static str],
}

/// The words of MySQL and SQLite.
const COMMON: Words = Words {
    rows: &[
        "CALL", "DELETE", "INSERT", "REPLACE", "SELECT", "TRUNCATE", "UPDATE", "WITH",
    ],
    modifiers: &[
        "FULLTEXT",
        "OR",
        "REPLACE",
        "SPATIAL",
        "TEMP",
        "TEMPORARY",
        "UNIQUE",
    ],
    objects: &[
        ("INDEX", Until::End),
        ("TABLE", Until::End),
        ("TABLES", Until::End),
        ("VIEW", Until::End),
    ],
    named: &[],
    keywords: &[],
};

const POSTGRES: Words = Words {
    rows: &[
        "CALL", "COMMENT", "DELETE", "INSERT", "MERGE", "SELECT", "TABLE", "TRUNCATE", "UPDATE",
        "VALUES", "WITH",
    ],
    modifiers: &[
        "CONSTRAINT",
        "GLOBAL",
        "LOCAL",
        "MATERIALIZED",
        "OR",
        "RECURSIVE",
        "REPLACE",
        "TEMP",
        "TEMPORARY",
        "UNIQUE",
        "UNLOGGED",
    ],
    objects: &[
        ("DOMAIN", Until::Options),
        ("INDEX", Until::Options),
        ("SCHEMA", Until::Element),
        ("SEQUENCE", Until::Options),
        ("TABLE", Until::Options),
        ("TYPE", Until::Definition),
        ("VIEW", Until::Options),
    ],
    named: &[
        "AGGREGATE",
        "EXTENSION",
        "FUNCTION",
        "PROCEDURE",
        "ROUTINE",
        "TRIGGER",
    ],
    keywords: &[
        "ACCESS",
        "CAST",
        "COLLATION",
        "CONVERSION",
        "COPY",
        "DECLARE",
        "DEFAULT",
        "FOREIGN",
        "GROUP",
        "LANGUAGE",
        "LISTEN",
        "MAPPING",
        "NOTIFY",
        "OPERATOR",
        "POLICY",
        "PUBLICATION",
        "RULE",
        "SECURITY",
        "STATISTICS",
        "SUBSCRIPTION",
        "SYSTEM",
        "TEXT",
        "TRANSFORM",
    ],
};

/// What starts a statement on something a schema holds.
const VERBS: [&str; 4] = ["ALTER", "CREATE", "DROP", "RENAME"];

/// What comes before options in parentheses.
const BEFORE_OPTIONS: [&str; 3] = ["OPTIONS", "SET", "WITH"];

/// What may stand before a name.
const BEFORE_NAME: [&str; 3] = ["EXISTS", "IF", "NOT"];

/// The keywords any other statement may start with.
const KEYWORDS: [&str; 57] = [
    "ANALYZE",
    "ATTACH",
    "BEGIN",
    "CHANGE",
    "CHECK",
    "CHECKSUM",
    "CLONE",
    "COMMIT",
    "DATABASE",
    "DEALLOCATE",
    "DESCRIBE",
    "DETACH",
    "DO",
    "END",
    "EVENT",
    "EXECUTE",
    "EXPLAIN",
    "FLUSH",
    "FUNCTION",
    "GRANT",
    "HANDLER",
    "IMPORT",
    "INSTALL",
    "INSTANCE",
    "KILL",
    "LOAD",
    "LOCK",
    "LOGFILE",
    "MASTER",
    "OPTIMIZE",
    "PRAGMA",
    "PREPARE",
    "PROCEDURE",
    "PURGE",
    "REINDEX",
    "RELEASE",
    "REPAIR",
    "REPLICA",
    "REPLICATION",
    "RESET",
    "REVOKE",
    "ROLE",
    "ROLLBACK",
    "SAVEPOINT",
    "SCHEMA",
    "SERVER",
    "SET",
    "SHOW",
    "START",
    "STOP",
    "TABLESPACE",
    "TRANSACTION",
    "TRIGGER",
    "UNLOCK",
    "USER",
    "VACUUM",
    "VIRTUAL",
];

/// What closes a statement that is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Until {
    /// Nothing before its end.
    End,
    /// The parenthesis of a list of options.
    Options,
    /// That parenthesis, as one of [`BEFORE_OPTIONS`] came.
    Parenthesis,
    /// The first value of a definition, as `CREATE TYPE t (DEFAULT = x)`.
    Definition,
    /// What a schema is made with, which may be a trigger.
    Element,
}

/// How far a statement is shown.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Stage {
    /// Nothing of it came yet.
    Start,
    /// One of [`VERBS`] came.
    Defining,
    /// `DROP` came, after which there are only names.
    Dropping,
    /// It is one that is shown.
    Open(Until),
    /// A name, or a part of one, is shown next.
    Naming,
    /// The name is, and the rest isn't.
    Named,
    /// Only the keywords that come next are.
    Keywords,
    /// No more of it is.
    Closed,
}

/// How far the statement is shown that a script is read into so far.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Reach {
    words: &'static Words,
    stage: Stage,
}

impl Reach {
    pub(super) const fn new(grammar: Grammar) -> Self {
        Self {
            words: match grammar {
                Grammar::Postgres => &POSTGRES,
                _ => &COMMON,
            },
            stage: Stage::Start,
        }
    }

    /// Whether `token`, the next of the script, can be shown.
    pub(super) fn takes(&mut self, token: Token<'_>) -> bool {
        if matches!(token.kind(), TokenKind::Terminator | TokenKind::Delimiter) {
            self.stage = Stage::Start;

            return true;
        }

        if token.is_significant() {
            self.stage = self.after(token);
        }

        self.stage != Stage::Closed
    }

    /// How far the statement is shown from `token` on.
    fn after(self, token: Token<'_>) -> Stage {
        let Self { words, stage } = self;
        let is_any = |words: &[&str]| is_any_word(token, words);
        let is_name = matches!(token.kind(), TokenKind::Word | TokenKind::QuotedIdentifier);
        let object = words
            .objects
            .iter()
            .find(|(word, _)| is_any(&[word]))
            .map(|(_, until)| *until);

        match stage {
            _ if token.kind() == TokenKind::ExecutableComment => Stage::Closed,
            Stage::Closed => Stage::Closed,
            Stage::Open(until) => until.after(token),
            Stage::Naming if is_any(&BEFORE_NAME) => Stage::Naming,
            Stage::Naming if is_name => Stage::Named,
            Stage::Named if token.text() == "." => Stage::Naming,
            Stage::Naming | Stage::Named => Stage::Closed,
            Stage::Start if is_any(words.rows) => Stage::Open(Until::End),
            Stage::Start if is_any(&["DROP"]) => Stage::Dropping,
            Stage::Start if is_any(&VERBS) => Stage::Defining,
            Stage::Defining | Stage::Dropping if is_any(words.modifiers) => stage,
            Stage::Dropping if object.is_some() || is_any(words.named) => Stage::Open(Until::End),
            Stage::Defining if is_any(words.named) => Stage::Naming,
            Stage::Defining if let Some(until) = object => Stage::Open(until),
            _ if is_any(&KEYWORDS) || is_any(words.keywords) => Stage::Keywords,
            _ => Stage::Closed,
        }
    }
}

impl Until {
    /// How far a statement that this closes is shown from `token` on.
    fn after(self, token: Token<'_>) -> Stage {
        let closes = match self {
            Self::End | Self::Options => false,
            Self::Parenthesis => token.text() == "(",
            Self::Definition => token.text() == "=",
            Self::Element => is_any_word(token, &["CREATE"]),
        };
        let until = match self {
            Self::Options | Self::Parenthesis if is_any_word(token, &BEFORE_OPTIONS) => {
                Self::Parenthesis
            }
            Self::Parenthesis => Self::Options,
            until => until,
        };

        if closes {
            Stage::Closed
        } else {
            Stage::Open(until)
        }
    }
}
