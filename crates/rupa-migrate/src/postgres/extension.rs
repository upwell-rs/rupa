//! PostgreSQL extensions and the native plan steps that create them.

use crate::{Engine, Plan};

/// The longest PostgreSQL identifier, in bytes (`NAMEDATALEN - 1`).
const MAX_NAME: usize = 63;

/// A PostgreSQL extension, such as `pg_trgm`. Its name is checked when the
/// value is built, so the native SQL [`PgPlanExt`] writes never holds
/// unchecked text.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Extension {
    name: &'static str,
}

/// An extension name that is not a plain lowercase name: 1 to 63 bytes of
/// `a`-`z`, `0`-`9`, `_` and `-` (as in `uuid-ossp`), not starting with a
/// digit. The name is always written double-quoted, so `-` is safe.
#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error(
    "`{0}` is not a valid extension name: use 1 to 63 of a-z, 0-9, _ and -, not starting with a digit"
)]
pub struct InvalidExtension(pub &'static str);

impl Extension {
    /// Trigram matching (`gin_trgm_ops`, `gist_trgm_ops`).
    pub const PG_TRGM: Self = Self::new("pg_trgm");

    /// B-tree-equivalent GiST classes for scalar types.
    pub const BTREE_GIST: Self = Self::new("btree_gist");

    /// The extension `name`.
    ///
    /// # Panics
    ///
    /// If `name` is not a valid extension name (see [`InvalidExtension`]);
    /// in a `const`, that fails the build. Use [`try_new`](Self::try_new)
    /// for a name that is not a literal.
    pub const fn new(name: &'static str) -> Self {
        match Self::try_new(name) {
            Ok(extension) => extension,
            Err(_) => panic!("invalid PostgreSQL extension name"),
        }
    }

    /// The extension `name`, if it is a valid extension name.
    pub const fn try_new(name: &'static str) -> Result<Self, InvalidExtension> {
        let bytes = name.as_bytes();
        let mut i = 0;

        if bytes.is_empty() || bytes.len() > MAX_NAME || bytes[0].is_ascii_digit() {
            return Err(InvalidExtension(name));
        }

        while i < bytes.len() {
            if !matches!(bytes[i], b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-') {
                return Err(InvalidExtension(name));
            }

            i += 1;
        }

        Ok(Self { name })
    }

    /// The extension's name.
    pub const fn name(self) -> &'static str {
        self.name
    }
}

/// PostgreSQL steps for a portable [`Plan`]: each is a native operation of
/// [`Engine::Postgres`], which every other engine refuses before anything
/// executes.
pub trait PgPlanExt: Sized {
    /// Creates `extension` unless it exists: `CREATE EXTENSION IF NOT
    /// EXISTS "<name>"`. rupa never installs an extension on its own, so a
    /// plan adds this before the indexes whose classes need it.
    fn create_extension(self, extension: Extension) -> Self;

    /// Drops `extension` if it exists: `DROP EXTENSION IF EXISTS "<name>"`.
    fn drop_extension(self, extension: Extension) -> Self;
}

impl PgPlanExt for Plan {
    fn create_extension(self, extension: Extension) -> Self {
        self.native(
            Engine::Postgres,
            format!("CREATE EXTENSION IF NOT EXISTS \"{}\"", extension.name),
        )
    }

    fn drop_extension(self, extension: Extension) -> Self {
        self.native(
            Engine::Postgres,
            format!("DROP EXTENSION IF EXISTS \"{}\"", extension.name),
        )
    }
}
