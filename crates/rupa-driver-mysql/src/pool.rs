//! Connection pooling on `r2d2`, and the registry driver for `mysql:` URLs.
//!
//! URLs are anything `mysql::Opts::from_url` parses, e.g.
//! `mysql://user:password@host:3306/db`. Connections always get
//! `CLIENT_FOUND_ROWS` (see the crate docs).
//!
//! A connection is discarded when it owes a rollback that cannot be sent;
//! `idle_timeout` and `max_lifetime` are enforced by r2d2.

use std::fmt;
use std::time::Duration;

use rupa_core::MySql;
use rupa_core::config::{DbConfig, MySqlOptions, PoolConfig};
use rupa_core::error::{ConnectError, DatabaseError};
use rupa_core::observe::Slow;
use rupa_core::pool::Pooled;
use rupa_core::pool::r2d2 as glue;
use rupa_core::sync::{Connect, OwnedTx, TxConnection};

use crate::{MySqlError, MySqlExecutor, found_rows};

/// A connection checked out of a [`MySqlPool`].
pub type MySqlConn = Pooled<r2d2::PooledConnection<MySqlManager>>;

/// A transaction that owns its pooled connection (what `begin` on the pool returns).
pub type MySqlPoolTx = OwnedTx<MySqlConn>;

/// Opens [`MySqlExecutor`]s for `r2d2`.
#[derive(Clone)]
pub struct MySqlManager {
    opts: mysql::Opts,
    slow: Slow,
}

impl MySqlManager {
    /// Connects with `opts` (plus `CLIENT_FOUND_ROWS`).
    pub fn new(opts: impl Into<mysql::Opts>) -> Self {
        Self {
            opts: found_rows(opts).into(),
            slow: Slow::default(),
        }
    }

    /// Connects with `opts` adjusted by `options` (plus `CLIENT_FOUND_ROWS`).
    pub fn with_options(opts: impl Into<mysql::Opts>, options: MySqlOptions) -> Self {
        let mut builder = found_rows(opts);
        if let Some(size) = options.statement_cache_size {
            builder = builder.stmt_cache_size(size);
        }

        if !options.init.is_empty() {
            builder = builder.init(options.init);
        }

        Self {
            opts: builder.into(),
            slow: Slow::default(),
        }
    }

    /// Reports statements that run for `threshold` or longer on the
    /// connections it opens as slow; `None` reports none as slow. A pool
    /// whose [`PoolConfig::slow_statement`] is set uses that instead. It has
    /// effect only with a feature that reports statements (`tracing`).
    pub fn slow_statement(mut self, threshold: Option<Duration>) -> Self {
        self.slow = Slow::from(threshold);

        self
    }

    /// Takes `config`'s slow-statement threshold, if it sets one.
    fn configured(self, config: &PoolConfig) -> Self {
        match config.slow_statement {
            Some(threshold) => self.slow_statement(Some(threshold)),
            None => self,
        }
    }
}

impl fmt::Debug for MySqlManager {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("MySqlManager")
            .field("host", &self.opts.get_ip_or_hostname())
            .field("port", &self.opts.get_tcp_port())
            .field("db", &self.opts.get_db_name())
            .field("user", &self.opts.get_user())
            .finish_non_exhaustive()
    }
}

impl r2d2::ManageConnection for MySqlManager {
    type Connection = MySqlExecutor;
    type Error = MySqlError;

    fn connect(&self) -> Result<MySqlExecutor, MySqlError> {
        let mut executor = MySqlExecutor::new(mysql::Conn::new(self.opts.clone())?);

        executor.slow = self.slow;

        Ok(executor)
    }

    fn is_valid(&self, conn: &mut MySqlExecutor) -> Result<(), MySqlError> {
        conn.clean()
    }

    fn has_broken(&self, conn: &mut MySqlExecutor) -> bool {
        holds_migration_state(conn) || (conn.is_dirty() && conn.clean().is_err())
    }
}

rupa_core::r2d2_pool! {
    /// A pool of MySQL connections; a [`Pool`](rupa_core::sync::Pool), so repository views run sync
    /// `&self` repositories and `pool.begin()?` opens an owned transaction.
    /// Cloning shares the pool.
    pub struct MySqlPool {
        manager: MySqlManager,
        dialect: MySql,
        error: MySqlError,
    }
}

impl MySqlPool {
    /// Builds a pool from `manager` with `config`'s sizing and timeouts,
    /// opening the first connection (so bad credentials fail here).
    pub fn new(manager: MySqlManager, config: &PoolConfig) -> Result<Self, MySqlError> {
        Self::build(manager.configured(config), glue::builder(config))
    }

    /// Builds a pool for a `mysql:` URL with the config's [`MySqlOptions`].
    pub fn connect(config: &DbConfig) -> Result<Self, ConnectError> {
        Self::new(manager(config)?, &config.pool)
            .map_err(|e| ConnectError::Connect(DatabaseError::new(e)))
    }
}

impl Connect for MySqlPool {
    type Connection = MySqlExecutor;

    fn connect(config: &DbConfig) -> Result<Self, ConnectError> {
        Self::connect(config)
    }

    fn connect_one(config: &DbConfig) -> Result<MySqlExecutor, ConnectError> {
        r2d2::ManageConnection::connect(&manager(config)?)
            .map_err(|e| ConnectError::Connect(DatabaseError::new(e)))
    }
}

/// The connection manager `config` describes.
fn manager(config: &DbConfig) -> Result<MySqlManager, ConnectError> {
    let opts = mysql::Opts::from_url(&config.url).map_err(ConnectError::invalid_url)?;

    Ok(MySqlManager::with_options(opts, config.driver.mysql()?).configured(&config.pool))
}

/// Whether a migration run left state on `conn`, so the pool must discard it
/// instead of handing it out again.
fn holds_migration_state(conn: &MySqlExecutor) -> bool {
    #[cfg(feature = "migrations")]
    let active = conn.migration.is_active();
    #[cfg(not(feature = "migrations"))]
    let active = {
        let _ = conn;

        false
    };

    active
}
