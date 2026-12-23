use std::path::PathBuf;

use rupa_migrate::VersionError;

use crate::SourcePosition;

/// A migration directory cannot be turned into a catalog.
#[derive(Debug, thiserror::Error)]
#[non_exhaustive]
pub enum Error {
    /// A Cargo build-script variable is missing.
    #[error("{0} is not set; call `compile` from a build script")]
    Env(&'static str),
    /// The stream name cannot be used as a generated file name.
    #[error("migration stream {0:?} must be nonempty ASCII letters, digits, '-' or '_'")]
    Stream(String),
    /// Reading or writing a file failed.
    #[error("cannot access {path}: {source}")]
    Io {
        /// The file or directory involved.
        path: PathBuf,
        /// The underlying failure.
        #[source]
        source: std::io::Error,
    },
    /// A path or migration source is not valid UTF-8.
    #[error("{0} is not valid UTF-8")]
    Utf8(PathBuf),
    /// Migration files must be regular files, so none points outside the
    /// migration directory.
    #[error("{0} is a symbolic link; migration files must be regular files")]
    Symlink(PathBuf),
    /// The entry does not follow the migration naming grammar.
    #[error(
        "{0}: expected `<version>_<snake_name>` as a `.sql`, `.down.sql`, `.snapshot.sql`, `.rs` or `.snapshot.rs` file or a directory containing `mod.rs`; `snapshots/` holds `.sql`, `.rs` and directory snapshots, and `down/` holds `.sql` down scripts"
    )]
    Name(PathBuf),
    /// The migration type implements both `Migration` and `PlannedMigration`.
    #[error(
        "{0}: implement either `PlannedMigration` (a plan) or `Migration` (a script), not both"
    )]
    MixedKinds(String),
    /// A `schema_change!` names its migration otherwise than its file does.
    #[error(
        "{path}:{at}: `schema_change!` declares `{found}`, but the file's name makes it `{expected}`"
    )]
    ChangeName {
        /// Logical path of the source.
        path: String,
        /// Where the name is written.
        at: SourcePosition,
        /// The name in `schema_change!`.
        found: String,
        /// The file's name in PascalCase.
        expected: String,
    },
    /// The `rupa:` frontmatter is not valid YAML for the known settings.
    #[error("{path}: invalid `rupa:` frontmatter: {source}")]
    Frontmatter {
        /// The offending source.
        path: PathBuf,
        /// The YAML parser's error, boxed to keep the error small.
        #[source]
        source: Box<serde_saphyr::Error>,
    },
    /// A helper file of a directory migration declares frontmatter, which
    /// only the migration root (`mod.rs`) may do.
    #[error("{0}: only a migration root may declare `rupa:` frontmatter")]
    HelperFrontmatter(PathBuf),
    /// A `.down.sql` file without a SQL migration of the same version and name.
    #[error("{0}: a down file needs a SQL migration with the same version and name")]
    UnpairedDown(PathBuf),
    /// A `.down.sql` file beside a Rust migration, which declares its down
    /// body in code.
    #[error("{0}: a Rust migration declares its down body in code, not in a `.down.sql` file")]
    RustDown(PathBuf),
    /// A down script for a snapshot, or a snapshot whose impl or
    /// `schema_change!` defines `down`. A snapshot is never undone.
    #[error("{0}: a snapshot has no down body; it is never undone")]
    SnapshotDown(PathBuf),
    /// A `.down.sql` file declares frontmatter; its migration's settings apply.
    #[error("{0}: a down file cannot declare `rupa:` frontmatter; its migration's settings apply")]
    DownFrontmatter(PathBuf),
    /// The name would generate the reserved type name `Self`.
    #[error("{0}: this name cannot be used because its migration type would be `Self`")]
    ReservedName(PathBuf),
    /// A SQL input path the runtime catalog would reject.
    #[error("{0:?} is not a portable input path; components must not contain ':' or '\\'")]
    InputPath(String),
    /// A lone carriage return in a SQL script, which the runtime catalog
    /// would reject.
    #[error("{0} contains a lone carriage return")]
    CarriageReturn(PathBuf),
    /// The file name's version is invalid for the configured scheme.
    #[error("{path}: {source}")]
    Version {
        /// The offending entry.
        path: PathBuf,
        /// The scheme's rejection.
        #[source]
        source: VersionError,
    },
    /// Two entries resolve to the same canonical version.
    #[error("{first} and {second} both declare migration version {version}")]
    Duplicate {
        /// The canonical version.
        version: String,
        /// The earlier entry.
        first: PathBuf,
        /// The later entry.
        second: PathBuf,
    },
    /// The directory contains no migrations.
    #[error("{0} contains no migrations")]
    Empty(PathBuf),
    /// A Rust migration does not parse, or its `schema_change!` is refused.
    /// Each of the parser's errors is shown with its place.
    #[error("{}", placed(path, source))]
    Parse {
        /// Logical path of the source.
        path: String,
        /// Where the first error is.
        at: SourcePosition,
        /// The parser's error, which may hold several.
        #[source]
        source: syn::Error,
    },
    /// A Rust migration reaches outside its own files.
    #[error("{path}: {violation}")]
    Isolation {
        /// Logical path of the source.
        path: String,
        /// What escaped the closure.
        violation: Violation,
    },
    /// A schema can't be turned into Rust types.
    #[cfg(feature = "schema")]
    #[error(transparent)]
    Schema(#[from] crate::SchemaError),
}

impl Error {
    /// What the parser refused of the source `path`.
    pub(super) fn parse(path: &str, source: syn::Error) -> Self {
        Self::Parse {
            path: path.to_owned(),
            at: SourcePosition::of(source.span()),
            source,
        }
    }
}

/// Every error of `source`, each with its place in `path`, one per line.
fn placed(path: &str, source: &syn::Error) -> String {
    let errors: Vec<String> = source
        .into_iter()
        .map(|error| format!("{path}:{}: {error}", SourcePosition::of(error.span())))
        .collect();

    errors.join("\n")
}

/// Code in a Rust migration that depends on something outside its own files.
///
/// Such code is not frozen with the migration, so a later change to it would
/// silently change what the migration does on a database it has not run on
/// yet. The checksum cannot catch that: it never covers a scripted
/// migration's code.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[non_exhaustive]
pub enum Violation {
    /// A `crate::` path names evolving application code.
    #[error(
        "`{0}` reaches application code; declare the shape this migration needs locally (e.g. a private `#[derive(rupa::Entity)]` struct)"
    )]
    CratePath(String),
    /// A `super::` path climbs above the migration's root module.
    #[error("`{0}` climbs above this migration's root module")]
    SuperPath(String),
    /// `#[path]` points a module at an arbitrary file.
    #[error("`#[path]` is not allowed; keep helper modules inside the migration directory")]
    PathAttribute,
    /// A single-file migration declares an out-of-line module.
    #[error(
        "out-of-line `mod {0};` needs a directory migration (`<version>_<name>/mod.rs`) so its file stays with the migration"
    )]
    OutOfLineModule(String),
    /// An `include*!` path leaves the migration's files.
    #[error("`{0}` includes a file outside this migration; move it into a directory migration")]
    Include(String),
    /// A `use` renames an `include*!` macro, whose calls the check could
    /// then no longer recognize.
    #[error(
        "`{0}` renames an include macro; call `include_str!`/`include_bytes!`/`include!` by name"
    )]
    IncludeRename(String),
}
