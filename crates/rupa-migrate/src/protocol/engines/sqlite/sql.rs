//! The SQLite migration protocol's SQL, over the journal table that
//! `sql/sqlite.sql` defines in `main`.

/// The journal table.
pub const JOURNAL: &str = "_rupa_migrations";

/// The journal's definition, comments included.
pub const CREATE: &str = include_str!("../../../../sql/sqlite.sql");

/// The `CREATE TABLE` statement of [`CREATE`], as `sqlite_schema` stores it:
/// from its first keyword to its last token.
pub fn definition() -> &'static str {
    let start = CREATE.find("CREATE TABLE").unwrap_or(0);

    CREATE[start..].trim_end()
}

/// The reserved objects present in `main`.
pub const RESERVED: &str = include_str!("../../../../sql/protocol/sqlite/reserved.sql");

/// The stored definition of table `?1`.
pub const TABLE_SQL: &str = include_str!("../../../../sql/protocol/sqlite/table_sql.sql");

/// Reserved objects besides the journal, or objects on the journal, such as
/// triggers. The journal has no automatic indexes.
pub const EXTRA: &str = include_str!("../../../../sql/protocol/sqlite/extra.sql");

/// The name and definition of every trigger and view in `main`, which run
/// later without the migration authorizer.
pub const BODIES: &str = include_str!("../../../../sql/protocol/sqlite/bodies.sql");

/// Header rows, and header rows for checksum format `?1`.
pub const HEADERS: &str = include_str!("../../../../sql/protocol/sqlite/headers.sql");

/// The journal's largest id, which its `sqlite_sequence` row must match.
pub const MAX_ID: &str = "SELECT coalesce(max(id), 0) FROM main._rupa_migrations";

/// The `sqlite_sequence` rows of the journal.
pub const SEQUENCE: &str = include_str!("../../../../sql/protocol/sqlite/sequence.sql");

/// User objects in `main`, which make a target without a journal unmanaged.
pub const USER_OBJECTS: &str = include_str!("../../../../sql/protocol/sqlite/user_objects.sql");

/// Inserts the header row: stream, scheme, checksum format.
pub const INSERT_HEADER: &str = include_str!("../../../../sql/protocol/sqlite/insert_header.sql");

/// The stored stream, scheme and owner claim.
pub const HEADER: &str = include_str!("../../../../sql/protocol/sqlite/header.sql");

/// The oldest running nontransactional attempt.
pub const UNRESOLVED: &str = include_str!("../../../../sql/protocol/sqlite/unresolved.sql");

/// The running transactional attempts, which reconciliation records as rolled back.
pub const RECONCILABLE: &str = include_str!("../../../../sql/protocol/sqlite/reconcilable.sql");

/// Records every running transactional attempt as rolled back.
pub const RECONCILE: &str = include_str!("../../../../sql/protocol/sqlite/reconcile.sql");

/// Attempt `?1`.
pub const ATTEMPT: &str = include_str!("../../../../sql/protocol/sqlite/attempt.sql");

/// Journals a running attempt: kind, version, checksum, policy, undone installation.
pub const INSERT_ATTEMPT: &str = include_str!("../../../../sql/protocol/sqlite/insert_attempt.sql");

/// Finishes running attempt `?1` with status `?2`, reason `?3` and evidence `?4`.
pub const FINISH: &str = include_str!("../../../../sql/protocol/sqlite/finish.sql");

/// Installed history, in installation order: completed installations no
/// completed reversal undoes.
pub const HISTORY: &str = include_str!("../../../../sql/protocol/sqlite/history.sql");

/// Coverage rows, in member order: each covered incremental with the
/// snapshot attempt or adoption event that covers it.
pub const COVERAGE: &str = include_str!("../../../../sql/protocol/sqlite/coverage.sql");

/// The newest forward attempt, if it neither completed nor was settled, and
/// how many parts of its migration are committed: those no completed or
/// settled attempt followed. While any is, no other migration is attempted.
pub const UNFINISHED: &str = include_str!("../../../../sql/protocol/sqlite/unfinished.sql");

/// Records a committed part: version, checksum, attempt.
pub const INSERT_PART: &str = include_str!("../../../../sql/protocol/sqlite/insert_part.sql");

/// Settles attempt `?1`, which left its migration unfinished, with status
/// `?2`, reason `?3` and evidence `?4`.
pub const SETTLE: &str = include_str!("../../../../sql/protocol/sqlite/settle.sql");

/// Completed installations and coverage claims, undone ones included.
pub const INITIALIZED: &str = include_str!("../../../../sql/protocol/sqlite/initialized.sql");

/// Records a covered incremental: version, checksum, covering snapshot
/// attempt or adoption event.
pub const INSERT_COVERED: &str = include_str!("../../../../sql/protocol/sqlite/insert_covered.sql");

/// Records an adoption event: boundary, reason, evidence.
pub const INSERT_ADOPTION: &str =
    include_str!("../../../../sql/protocol/sqlite/insert_adoption.sql");

/// A fresh owner token.
pub const TOKEN: &str = "SELECT lower(hex(randomblob(16)))";

/// Claims an unowned target for token `?1`.
pub const CLAIM: &str = include_str!("../../../../sql/protocol/sqlite/claim.sql");

/// The stored owner claim.
pub const OWNER: &str = "SELECT owner FROM main._rupa_migrations WHERE kind = 'init'";

/// Releases the claim of token `?1`.
pub const UNCLAIM: &str = include_str!("../../../../sql/protocol/sqlite/unclaim.sql");

/// Records that an operator released a stale claim: reason `?1`, evidence `?2`.
pub const CLAIM_RELEASED: &str = include_str!("../../../../sql/protocol/sqlite/claim_released.sql");

/// `writable_schema`, which must be off.
pub const WRITABLE_SCHEMA: &str = "PRAGMA writable_schema";

/// Attached databases besides `main` and `temp`.
pub const ATTACHED: &str = include_str!("../../../../sql/protocol/sqlite/attached.sql");

/// Objects in the `temp` namespace.
pub const TEMPORARY: &str = "SELECT count(*) FROM temp.sqlite_schema";

/// Opens the read snapshot inspection reads in, without a writer lock.
pub const READ: &str = "BEGIN DEFERRED";

/// The running attempts, oldest first.
pub const RUNNING: &str = include_str!("../../../../sql/protocol/sqlite/running.sql");
