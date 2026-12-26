//! [`JournalMode`]: how SQLite keeps its rollback journal.

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

/// A mode of SQLite's `PRAGMA journal_mode`.
///
/// In configuration it is the mode's name in lowercase (`"wal"`); reading
/// accepts any letter case, as SQLite does.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum JournalMode {
    /// The journal is deleted after each transaction; SQLite's default.
    Delete,
    /// The journal is truncated to zero length instead of deleted.
    Truncate,
    /// The journal is kept, its header overwritten with zeros.
    Persist,
    /// The journal is kept in memory; a crash may corrupt the database.
    Memory,
    /// A write-ahead log, so readers and a writer don't block each other.
    Wal,
    /// No journal, so no rollback; a crash may corrupt the database.
    Off,
}

impl JournalMode {
    /// Every mode.
    pub(super) const ALL: [Self; 6] = [
        Self::Delete,
        Self::Truncate,
        Self::Persist,
        Self::Memory,
        Self::Wal,
        Self::Off,
    ];

    /// The mode's name in lowercase, as SQLite takes it.
    pub const fn as_str(self) -> &'static str {
        match self {
            Self::Delete => "delete",
            Self::Truncate => "truncate",
            Self::Persist => "persist",
            Self::Memory => "memory",
            Self::Wal => "wal",
            Self::Off => "off",
        }
    }
}

impl Serialize for JournalMode {
    fn serialize<S: Serializer>(&self, s: S) -> Result<S::Ok, S::Error> {
        s.serialize_str(self.as_str())
    }
}

impl<'de> Deserialize<'de> for JournalMode {
    /// The error never quotes the text, which may be a secret that ended up
    /// in the wrong place.
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        let text = String::deserialize(d)?;

        Self::ALL
            .into_iter()
            .find(|mode| text.eq_ignore_ascii_case(mode.as_str()))
            .ok_or_else(|| {
                de::Error::custom(format_args!(
                    "invalid `journal_mode`: expected one of `{}`",
                    Self::ALL.map(Self::as_str).join("`, `")
                ))
            })
    }
}
