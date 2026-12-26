//! The targets events are emitted under.

/// The target of statement events.
pub(in crate::observe) const STATEMENT_TARGET: &str = "rupa::statement";
/// The target of events about the later rows of a stream.
pub(in crate::observe) const FETCH_TARGET: &str = "rupa::fetch";
/// The target of transaction events.
pub(in crate::observe) const TRANSACTION_TARGET: &str = "rupa::transaction";
/// The target of connection events.
pub(in crate::observe) const CONNECTION_TARGET: &str = "rupa::connection";
/// The target of events about waiting for a connection of a pool.
pub(in crate::observe) const POOL_TARGET: &str = "rupa::pool";
/// The target of events about migrations, their runs and their schema changes.
pub(in crate::observe) const MIGRATION_TARGET: &str = "rupa::migration";
