//! Streamed results on [`MySqlExecutor`]: its sync `Portal`, and the
//! cursor it reads with.

use std::num::NonZeroUsize;
use std::sync::MutexGuard;

use mysql::prelude::Queryable;
use mysql::{Binary, Conn, QueryResult};
use rupa_core::ir::Statement;
use rupa_core::query::Expect;
use rupa_core::row::RowCursor;
use rupa_core::sync::Portal;
use rupa_core::tx::Reading;
use rupa_core::{RowError, SqlType, Value};
use self_cell::{MutBorrow, self_cell};

use crate::value::{from_mysql, params};
use crate::{MySqlError, MySqlExecutor};

/// A result read from the wire, borrowing its connection for `'a`.
type Results<'a> = QueryResult<'a, 'a, 'a, Binary>;

self_cell!(
    /// Rows read from the wire as the caller iterates: the `mysql` crate's
    /// result, which borrows the connection from the lock guard owned with
    /// it. Dropping it reads the rest of the result and discards it, then
    /// releases the lock.
    struct Lazy<'c> {
        owner: MutBorrow<MutexGuard<'c, Conn>>,

        #[not_covariant]
        dependent: Results,
    }
);

/// A streamed result on a [`MySqlExecutor`], read from the wire as the
/// caller iterates; batches are grouped on the client. It holds the
/// connection's lock while it lives, and the executor's other statements
/// fail with `TxError::Busy` on any thread, without waiting. Statements
/// that passed their busy check before it opened finish first: it waits
/// for them before it takes the lock.
///
/// MySQL sends the whole result once the statement runs. Dropped early, the
/// cursor reads the rest from the wire and discards it before it releases
/// the connection, so nothing is owed, but the drop takes as long as
/// reading the rest.
pub struct MySqlCursor<'c> {
    rows: Lazy<'c>,
    current: Option<Lent>,
    _reading: Reading<'c>,
}

/// The row a [`MySqlCursor`] lends, as the `mysql` crate read it.
struct Lent(mysql::Row);

impl rupa_core::Row for Lent {
    fn len(&self) -> usize {
        self.0.len()
    }

    fn get(&self, index: usize, ty: SqlType) -> Result<Value, RowError> {
        let value = self.0.as_ref(index).ok_or(RowError::IndexOutOfRange {
            index,
            len: self.0.len(),
        })?;

        from_mysql(value, ty, index)
    }
}

impl RowCursor for MySqlCursor<'_> {
    type Error = MySqlError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa_core::Row, MySqlError>> {
        match self.rows.with_dependent_mut(|_, rows| rows.next())? {
            Ok(row) => Some(Ok(self.current.insert(Lent(row)))),
            Err(error) => Some(Err(error.into())),
        }
    }
}

/// Every result is read lazily; the batch size is not needed. See
/// [`MySqlCursor`].
impl Portal for MySqlExecutor {
    type Cursor<'c> = MySqlCursor<'c>;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        _expect: Expect,
        _batch: Option<NonZeroUsize>,
    ) -> Result<MySqlCursor<'c>, MySqlError> {
        #[cfg(feature = "migrations")]
        self.migration.outside_run()?;

        let reading = self.gate.read()?;

        self.gate.wait_idle();

        let mut conn = self.raw_lock();

        self.clean_on(&mut conn)?;

        let rendered = rupa_sql::render_cached(&statement, &self.dialect)?;
        let params = params(&rendered.params)?;
        let rows = Lazy::try_new(MutBorrow::new(conn), |conn| {
            conn.borrow_mut().exec_iter(&*rendered.sql, params)
        })?;

        Ok(MySqlCursor {
            rows,
            current: None,
            _reading: reading,
        })
    }
}
