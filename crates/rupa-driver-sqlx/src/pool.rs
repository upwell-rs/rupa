//! Connection pooling on `deadpool`, and the registry drivers.
//!
//! # Why not sqlx's own pool
//!
//! A pooled rupa connection carries state sqlx's pool can't hold: the
//! rollback a dropped transaction still owes (see the crate docs), which must
//! be sent before anyone else uses the connection. `deadpool` lets the pool
//! own [`SqlxExecutor`]s, so that state travels with the connection and is
//! settled when it is recycled, exactly as in the tokio-postgres driver.
//! Pool sizing and timeouts come from the same [`PoolConfig`] as every other
//! driver. sqlx still does everything below the connection: the wire
//! protocol, TLS, and the prepared-statement cache.
//!
//! The pool needs a tokio runtime, as sqlx's `runtime-tokio` does.
//!
//! # Recycling
//!
//! A connection returned while its transaction is still open (dropped or
//! cancelled before `commit` or `rollback`), owing an advisory-lock
//! release, or holding a migration run's state is closed at once, so its
//! locks and snapshot end with the session instead of waiting idle in the
//! pool ([`Checkout`](glue::Checkout)). The exception is in-memory SQLite,
//! whose single connection is the database: that one is kept
//! ([`SqlxManager::retention`]) and rolled back before reuse, or discarded
//! if that fails. A connection is also discarded when recycled if a
//! statement failed in a way that broke it (I/O, TLS, protocol), if it is
//! older than `max_lifetime`, or idle for longer than `idle_timeout`.

use std::fmt;
use std::sync::Arc;
use std::time::Duration;

use deadpool::managed::{self, Metrics, RecycleError, RecycleResult};
use rupa_core::asynchronous::{Connect, OwnedTx, Pool, TxConnection};
use rupa_core::config::{DbConfig, PoolConfig};
use rupa_core::dialect::Dialect as _;
use rupa_core::error::{ConnectError, DatabaseError};
use rupa_core::observe::{Slow, Work};
use rupa_core::pool::deadpool::{self as glue, Expiry, Retention};
use rupa_core::pool::{PoolStatus, Pooled};
use sqlx::ConnectOptions as _;

use crate::{Backend, SqlxError, SqlxExecutor};

/// A database with a pool: how a [`DbConfig`] becomes a [`SqlxManager`].
/// Implemented for each database enabled by a cargo feature.
pub trait PoolBackend: Backend {
    /// The pool manager `config` describes.
    #[doc(hidden)]
    fn manager(config: &DbConfig) -> Result<SqlxManager<Self>, ConnectError>;
}

/// sqlx's connection settings for `DB` (`PgConnectOptions`, ...).
pub type ConnectOptions<DB> = <<DB as sqlx::Database>::Connection as sqlx::Connection>::Options;

/// A connection checked out of a [`SqlxPool`].
pub type SqlxConn<DB> = Pooled<glue::Checkout<SqlxManager<DB>>>;

/// A transaction that owns its pooled connection (what `begin` on the pool returns).
pub type SqlxPoolTx<DB> = OwnedTx<SqlxConn<DB>>;

/// Opens and recycles [`SqlxExecutor`]s for `deadpool`.
pub struct SqlxManager<DB: Backend> {
    options: ConnectOptions<DB>,
    connect_timeout: Option<Duration>,
    init: Arc<[String]>,
    max_connections: Option<u32>,
    retention: Retention,
    expiry: Expiry,
    slow: Slow,
}

impl<DB: Backend> SqlxManager<DB> {
    /// Connects with sqlx's `options` (e.g. a `PgConnectOptions` parsed
    /// from a URL and adjusted).
    pub fn new(options: ConnectOptions<DB>) -> Self {
        Self {
            options,
            connect_timeout: None,
            init: Arc::new([]),
            max_connections: None,
            retention: Retention::Close,
            expiry: Expiry::default(),
            slow: Slow::default(),
        }
    }

    /// Fails opening a connection that takes longer than `timeout`.
    pub fn connect_timeout(mut self, timeout: Option<Duration>) -> Self {
        self.connect_timeout = timeout;
        self
    }

    /// Runs `statements` on every new connection, e.g. `SET` statements or
    /// `ATTACH DATABASE`.
    pub fn init(mut self, statements: impl IntoIterator<Item = String>) -> Self {
        self.init = statements.into_iter().collect();
        self
    }

    /// Caps the pool at `n` connections whatever its [`PoolConfig`] says
    /// (an in-memory SQLite database must have exactly one).
    pub fn max_connections(mut self, n: Option<u32>) -> Self {
        self.max_connections = n;
        self
    }

    /// Whether a connection returned owing only the rollback of a dropped
    /// transaction is closed ([`Retention::Close`], the default) or kept
    /// and rolled back on its next checkout ([`Retention::Keep`], what an
    /// in-memory SQLite database needs, its one connection being the
    /// database).
    pub fn retention(mut self, retention: Retention) -> Self {
        self.retention = retention;
        self
    }

    /// Discards connections that are too old or were idle too long when
    /// they are recycled.
    pub fn expiry(mut self, expiry: Expiry) -> Self {
        self.expiry = expiry;
        self
    }

    /// Reports a statement that runs for `threshold` or longer on one of
    /// the connections as slow. It has effect only with a feature that
    /// reports statements (`tracing` or `log`). [`SqlxPool::new`] replaces it
    /// when its [`PoolConfig::slow_statement`] is set.
    pub fn slow_statement(mut self, threshold: Option<Duration>) -> Self {
        self.slow = Slow::from(threshold);

        self
    }

    /// sqlx's connection settings.
    pub fn options(&self) -> &ConnectOptions<DB> {
        &self.options
    }

    /// Opens and initializes one connection.
    pub async fn connect(&self) -> Result<SqlxExecutor<DB>, SqlxError> {
        Work::Connection(DB::Dialect::default().id())
            .awaited(self.open())
            .await
    }

    /// [`connect`](Self::connect), unreported.
    async fn open(&self) -> Result<SqlxExecutor<DB>, SqlxError> {
        let connect = self.options.connect();
        let conn = match self.connect_timeout {
            None => connect.await?,
            Some(timeout) => tokio::time::timeout(timeout, connect).await.map_err(|_| {
                sqlx::Error::Io(std::io::Error::new(
                    std::io::ErrorKind::TimedOut,
                    format!("connecting took longer than {timeout:?}"),
                ))
            })??,
        };
        let mut conn = SqlxExecutor::new(conn);

        conn.slow = self.slow;

        for statement in self.init.iter() {
            conn.run_script(statement).await?;
        }

        Ok(conn)
    }
}

impl<DB: PoolBackend> SqlxManager<DB> {
    /// Builds the manager a [`DbConfig`] describes (URL and driver options).
    pub fn from_config(config: &DbConfig) -> Result<Self, ConnectError> {
        DB::manager(config)
    }
}

impl<DB: Backend> Clone for SqlxManager<DB> {
    fn clone(&self) -> Self {
        Self {
            options: self.options.clone(),
            connect_timeout: self.connect_timeout,
            init: self.init.clone(),
            max_connections: self.max_connections,
            retention: self.retention,
            expiry: self.expiry,
            slow: self.slow,
        }
    }
}

impl<DB: Backend> fmt::Debug for SqlxManager<DB> {
    /// sqlx's options redact the password.
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SqlxManager")
            .field("options", &self.options)
            .field("connect_timeout", &self.connect_timeout)
            .field("init", &self.init)
            .field("max_connections", &self.max_connections)
            .field("retention", &self.retention)
            .field("expiry", &self.expiry)
            .field("slow_statement", &self.slow)
            .finish()
    }
}

impl<DB: Backend> managed::Manager for SqlxManager<DB> {
    type Type = SqlxExecutor<DB>;
    type Error = SqlxError;

    async fn create(&self) -> Result<SqlxExecutor<DB>, SqlxError> {
        self.connect().await
    }

    async fn recycle(
        &self,
        conn: &mut SqlxExecutor<DB>,
        metrics: &Metrics,
    ) -> RecycleResult<SqlxError> {
        if conn.is_broken() {
            return Err(RecycleError::message(
                "connection broken by an earlier error",
            ));
        }

        if conn.holds_session_state() {
            return Err(RecycleError::message(
                "migration run left state on the connection",
            ));
        }

        self.expiry.check(metrics)?;

        conn.clean().await.map_err(RecycleError::Backend)
    }
}

/// A pool of sqlx connections. It is a
/// [`Connection`](rupa_core::connection::Connection): each statement runs on
/// a connection checked out for it, and `pool.begin().await?` opens an owned
/// transaction. Cloning shares the pool.
pub struct SqlxPool<DB: Backend> {
    pool: managed::Pool<SqlxManager<DB>>,
    dialect: DB::Dialect,
}

impl<DB: Backend> SqlxPool<DB> {
    /// Builds a pool from `manager` with `config`'s sizing and timeouts, and
    /// opens the first connection (so bad credentials fail here).
    pub async fn new(mut manager: SqlxManager<DB>, config: &PoolConfig) -> Result<Self, SqlxError> {
        let max_size = manager
            .max_connections
            .map_or(config.max_size, |cap| cap.min(config.max_size));

        manager.slow = manager.slow.in_pool(config);

        let manager = manager.expiry(Expiry::from_config(config));
        let pool = glue::builder(manager, config, max_size)
            .build()
            .map_err(|e| SqlxError::Pool(Box::new(e)))?;
        let pool = Self::from_deadpool(pool);

        drop(pool.get().await?);

        Ok(pool)
    }

    /// Wraps a `deadpool` pool built elsewhere.
    pub fn from_deadpool(pool: managed::Pool<SqlxManager<DB>>) -> Self {
        Self {
            pool,
            dialect: DB::Dialect::default(),
        }
    }

    /// The underlying `deadpool` pool.
    pub fn deadpool(&self) -> &managed::Pool<SqlxManager<DB>> {
        &self.pool
    }
}

impl<DB: PoolBackend> SqlxPool<DB> {
    /// Builds a pool for `config`'s URL with its driver options (see the
    /// database's module).
    pub async fn connect(config: &DbConfig) -> Result<Self, ConnectError> {
        let manager = SqlxManager::from_config(config)?;

        Self::new(manager, &config.pool)
            .await
            .map_err(|e| ConnectError::Connect(DatabaseError::new(e)))
    }
}

impl<DB: PoolBackend> Connect for SqlxPool<DB> {
    type Connection = SqlxExecutor<DB>;

    async fn connect(config: &DbConfig) -> Result<Self, ConnectError> {
        Self::connect(config).await
    }

    async fn connect_one(config: &DbConfig) -> Result<SqlxExecutor<DB>, ConnectError> {
        SqlxManager::<DB>::from_config(config)?
            .slow_statement(config.pool.slow_statement)
            .connect()
            .await
            .map_err(|e| ConnectError::Connect(DatabaseError::new(e)))
    }
}

impl<DB: Backend> Clone for SqlxPool<DB> {
    fn clone(&self) -> Self {
        Self {
            pool: self.pool.clone(),
            dialect: self.dialect,
        }
    }
}

impl<DB: Backend> fmt::Debug for SqlxPool<DB> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("SqlxPool")
            .field("manager", self.pool.manager())
            .field("status", &self.status())
            .finish()
    }
}

rupa_core::pool_executor!(async, [DB: Backend] SqlxPool<DB>, |pool| &pool.dialect);

impl<DB: Backend> Pool for SqlxPool<DB> {
    type Conn = SqlxConn<DB>;

    async fn get(&self) -> Result<SqlxConn<DB>, SqlxError> {
        let retention = self.pool.manager().retention;

        Work::Checkout(self.dialect.id())
            .awaited(glue::get_with(&self.pool, retention, SqlxError::Pool))
            .await
    }

    fn status(&self) -> PoolStatus {
        glue::status(&self.pool)
    }
}

#[cfg(all(test, feature = "_sqlite"))]
mod tests;
