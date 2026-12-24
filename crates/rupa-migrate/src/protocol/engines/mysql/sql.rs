//! The MySQL migration protocol's SQL, over the journal table that
//! `sql/mysql.sql` defines in the selected database, the owned namespace.

/// The journal table.
pub const JOURNAL: &str = "_rupa_migrations";

/// The journal's definition.
pub const CREATE: &str = include_str!("../../../../sql/mysql.sql");

/// The journal's columns, as [`SIGNATURE`] reports them.
pub const COLUMNS: &str = "id bigint not null, kind varchar(16) not null, version varchar(255), checksum binary(32), policy varchar(16), status varchar(16), reason text, evidence text, started_at datetime(6) not null, finished_at datetime(6), schema_version int, stream varchar(255), scheme varchar(64), checksum_format varchar(64), owner varchar(64), undoes bigint, covered_by bigint";

/// One row describing the connection: autocommit, the selected database and
/// the session `sql_mode`.
pub const DESCRIBE: &str = "SELECT @@SESSION.autocommit, DATABASE(), @@SESSION.sql_mode";

/// Fails with [`IN_TRANSACTION`] while any transaction is active, including
/// read-only snapshots `information_schema.innodb_trx` does not list.
/// Otherwise it only makes the next transaction read-write, the default.
pub const TRANSACTION_PROBE: &str = "SET TRANSACTION READ WRITE";

/// The SQLSTATE of `ER_CANT_CHANGE_TX_CHARACTERISTICS` (1568), raised by
/// [`TRANSACTION_PROBE`].
pub const IN_TRANSACTION: &str = "25001";

/// The column signature of table `?` in the selected database.
pub const SIGNATURE: &str = include_str!("../../../../sql/protocol/mysql/signature.sql");

/// Reserved tables present in the selected database.
pub const RESERVED_COUNT: &str = include_str!("../../../../sql/protocol/mysql/reserved_count.sql");

/// Unexpected reserved tables, a non-InnoDB journal, triggers on reserved
/// tables, header rows, and header rows for checksum format `?`.
pub const INTEGRITY: &str = include_str!("../../../../sql/protocol/mysql/integrity.sql");

/// User tables, views, routines and events, which make a database without a
/// journal unmanaged.
pub const USER_OBJECTS: &str = include_str!("../../../../sql/protocol/mysql/user_objects.sql");

/// Inserts the header row: stream, scheme, checksum format.
pub const INSERT_HEADER: &str = include_str!("../../../../sql/protocol/mysql/insert_header.sql");

/// The stored stream and scheme, and the oldest running attempt. MySQL
/// journals only nontransactional attempts, so every running one is unresolved.
pub const HEADER: &str = include_str!("../../../../sql/protocol/mysql/header.sql");

/// Installed history, in installation order: completed installations no
/// completed reversal undoes.
pub const HISTORY: &str = include_str!("../../../../sql/protocol/mysql/history.sql");

/// Coverage rows, in member order: each covered incremental with the
/// snapshot attempt or adoption event that covers it.
pub const COVERAGE: &str = include_str!("../../../../sql/protocol/mysql/coverage.sql");

/// Completed installations and coverage claims, undone ones included.
pub const INITIALIZED: &str = include_str!("../../../../sql/protocol/mysql/initialized.sql");

/// Records a covered incremental: version, checksum, covering snapshot
/// attempt or adoption event.
pub const INSERT_COVERED: &str = include_str!("../../../../sql/protocol/mysql/insert_covered.sql");

/// Records an adoption event: boundary, reason, evidence.
pub const INSERT_ADOPTION: &str =
    include_str!("../../../../sql/protocol/mysql/insert_adoption.sql");

/// Journals a running attempt: kind, version, checksum, policy, undone installation.
pub const INSERT_ATTEMPT: &str = include_str!("../../../../sql/protocol/mysql/insert_attempt.sql");

/// Finishes a running attempt with a status, reason and evidence; the
/// attempt id is bound last.
pub const FINISH: &str = include_str!("../../../../sql/protocol/mysql/finish.sql");

/// Attempt `?`, locked for its resolution.
pub const ATTEMPT: &str = include_str!("../../../../sql/protocol/mysql/attempt.sql");

/// The session's own `lock_wait_timeout` and `innodb_lock_wait_timeout`.
pub const TIMEOUTS: &str = "SELECT @@SESSION.lock_wait_timeout, @@SESSION.innodb_lock_wait_timeout";

/// Sets the session's `lock_wait_timeout` and `innodb_lock_wait_timeout`, in
/// that order.
pub const SET_TIMEOUTS: &str = "SET SESSION lock_wait_timeout = ?, innodb_lock_wait_timeout = ?";

/// Whether this session holds the named lock `?`.
pub const HOLDS_LOCK: &str = "SELECT COALESCE(IS_USED_LOCK(?) = CONNECTION_ID(), 0)";

/// Opens the read-only snapshot inspection reads in, which the server
/// refuses to write through.
pub const READ_ONLY: &str = "START TRANSACTION WITH CONSISTENT SNAPSHOT, READ ONLY";

/// Whether any session holds the named lock `?`.
pub const LOCKED: &str = "SELECT IS_USED_LOCK(?) IS NOT NULL";

/// The stored stream and scheme.
pub const STORED: &str = include_str!("../../../../sql/protocol/mysql/stored.sql");

/// The running attempts, oldest first.
pub const RUNNING: &str = include_str!("../../../../sql/protocol/mysql/running.sql");
