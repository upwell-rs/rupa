//! The PostgreSQL migration protocol's SQL, over the journal table that
//! `sql/postgres.sql` defines. Statements that name the journal take its
//! name qualified with the owned namespace.
//!
//! An operator that fits its operands' types exactly wins over one of
//! `pg_catalog` that needs a conversion, whatever schema of the search path it
//! is in, and its function runs as the migration role. So every operand here
//! has a type `pg_catalog` has the operator for: `name` is cast before `||`.

/// The journal table.
pub const JOURNAL: &str = "_rupa_migrations";

/// The journal's definition, which names the journal unqualified.
pub const CREATE: &str = include_str!("../../../../sql/postgres.sql");

/// [`CREATE`] with the journal qualified as `journal`.
pub fn create(journal: &str) -> String {
    CREATE.replacen(
        &format!("CREATE TABLE {JOURNAL}"),
        &format!("CREATE TABLE {journal}"),
        1,
    )
}

/// Every reserved relation the journal creates: the table, its primary key
/// and its identity sequence.
pub const RELATIONS: [&str; 3] = [JOURNAL, "_rupa_migrations_pkey", "_rupa_migrations_id_seq"];

/// The journal's columns, as [`SIGNATURE`] reports them.
pub const COLUMNS: &str = "id bigint not null, kind text not null, version text, checksum bytea, policy text, status text, reason text, evidence text, started_at timestamp with time zone not null, finished_at timestamp with time zone, schema_version integer, stream text, scheme text, checksum_format text, owner text, undoes bigint, covered_by bigint";

/// The column signature of table `$2` in namespace `$1`.
pub const SIGNATURE: &str = include_str!("../../../../sql/protocol/postgres/signature.sql");

/// One row describing the connection: the transaction start, the string
/// setting, the database and the current schema.
pub const DESCRIBE: &str = include_str!("../../../../sql/protocol/postgres/describe.sql");

/// The session's `standard_conforming_strings`, read again before each
/// script and each later statement of an autocommit script.
pub const STANDARD_STRINGS: &str =
    "SELECT pg_catalog.current_setting('standard_conforming_strings')";

/// The transaction start, read again in a later request: outside a
/// transaction every request runs in its own implicit one, so the two reads
/// agree only inside an application transaction, under either protocol.
pub const TRANSACTION_START: &str = "SELECT pg_catalog.transaction_timestamp()::pg_catalog.text";

/// The session's own `statement_timeout` and `lock_timeout`.
pub const TIMEOUTS: &str = include_str!("../../../../sql/protocol/postgres/timeouts.sql");

/// Sets the session's `statement_timeout` to `$1` and `lock_timeout` to
/// `$2` beyond the current transaction; `NULL` keeps a setting as it is.
pub const SET_TIMEOUTS: &str = include_str!("../../../../sql/protocol/postgres/set_timeouts.sql");

/// Whether this session holds the advisory lock split into `$1`/`$2`.
pub const HOLDS_LOCK: &str = include_str!("../../../../sql/protocol/postgres/holds_lock.sql");

/// Reserved relations present in namespace `$1`.
pub const RESERVED_COUNT: &str =
    include_str!("../../../../sql/protocol/postgres/reserved_count.sql");

/// User objects in namespace `$1`, which make a target without a journal unmanaged.
pub const USER_OBJECTS: &str = include_str!("../../../../sql/protocol/postgres/user_objects.sql");

/// In namespace `$1`: unexpected reserved relations, triggers on the
/// journal, header rows, and header rows for checksum format `$2`.
pub fn integrity(journal: &str) -> String {
    let relations = RELATIONS.map(|name| format!("'{name}'")).join(", ");

    format!(
        include_str!("../../../../sql/protocol/postgres/integrity.sql"),
        journal = journal,
        relations = relations,
        table = JOURNAL
    )
}

/// Inserts the header row: stream, scheme, checksum format.
pub fn insert_header(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/insert_header.sql"),
        journal = journal
    )
}

/// The stored stream and scheme, and the oldest running nontransactional attempt.
pub fn header(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/header.sql"),
        journal = journal
    )
}

/// Installed history, in installation order: completed installations no
/// completed reversal undoes.
pub fn history(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/history.sql"),
        journal = journal
    )
}

/// Coverage rows, in member order: each covered incremental with the
/// snapshot attempt or adoption event that covers it.
pub fn coverage(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/coverage.sql"),
        journal = journal
    )
}

/// The newest forward attempt, if it neither completed nor was settled, and
/// how many parts of its migration are committed: those no completed or
/// settled attempt followed. While any is, no other migration is attempted.
pub fn unfinished(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/unfinished.sql"),
        journal = journal
    )
}

/// Records a committed part of version `$1`, checksum `$2`, by attempt `$3`.
pub fn insert_part(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/insert_part.sql"),
        journal = journal
    )
}

/// Settles attempt `$1`, which left its migration unfinished, with status
/// `$2`, reason `$3` and evidence `$4`.
pub fn settle(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/settle.sql"),
        journal = journal
    )
}

/// Completed installations and coverage claims, undone ones included.
pub fn initialized(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/initialized.sql"),
        journal = journal
    )
}

/// Records a covered incremental: version `$1`, checksum `$2`, covered by
/// snapshot attempt or adoption event `$3`.
pub fn insert_covered(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/insert_covered.sql"),
        journal = journal
    )
}

/// Records an adoption event through version `$1`, with reason `$2` and
/// evidence `$3`, returning its id.
pub fn insert_adoption(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/insert_adoption.sql"),
        journal = journal
    )
}

/// Journals a running attempt of kind `$1`, version `$2`, checksum `$3` and
/// policy `$4`, undoing installation `$5`, returning its id.
pub fn insert_attempt(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/insert_attempt.sql"),
        journal = journal
    )
}

/// Finishes running attempt `$1` with status `$2`, reason `$3` and evidence `$4`.
pub fn finish(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/finish.sql"),
        journal = journal
    )
}

/// Records every running transactional attempt as rolled back, returning their ids.
pub fn reconcile(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/reconcile.sql"),
        journal = journal
    )
}

/// Attempt `$1`, locked for its resolution.
pub fn attempt(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/attempt.sql"),
        journal = journal
    )
}

/// Opens the read-only snapshot inspection reads in, which the server
/// refuses to write through.
pub const READ_ONLY: &str = "BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY";

/// Whether any session of the current database holds the advisory lock
/// split into `$1`/`$2`.
pub const LOCKED: &str = include_str!("../../../../sql/protocol/postgres/locked.sql");

/// The stored stream and scheme.
pub fn stored(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/stored.sql"),
        journal = journal
    )
}

/// The running attempts, oldest first.
pub fn running(journal: &str) -> String {
    format!(
        include_str!("../../../../sql/protocol/postgres/running.sql"),
        journal = journal
    )
}
