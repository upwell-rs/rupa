//! Another PostgreSQL session that watches the one under test, and the
//! server-side cursors a session has open.

use rupa::asynchronous::Executor;
use rupa::prelude::*;
use rupa_driver_sqlx::postgres::PgExecutor;
use rupa_driver_sqlx::sqlx::{self, Connection as _, PgConnection};

use crate::Count;

/// The cursors rupa declared on `e`'s session.
pub(crate) async fn open_cursors(e: &impl Executor) -> i64 {
    let counts = raw()
        .sql("SELECT count(*)::int8 FROM pg_cursors WHERE name LIKE 'rupa\\_%'")
        .rows::<Vec<Count>>()
        .execute(e)
        .await
        .expect("counted");

    counts[0].0
}

/// Another session, watching the session `pid`.
pub(crate) struct Observer {
    conn: PgConnection,
    pid: i32,
}

impl Observer {
    /// Connects to `url` to watch `exec`'s session.
    pub(crate) async fn of(exec: &mut PgExecutor, url: &str) -> Self {
        let pid = sqlx::query_scalar("SELECT pg_backend_pid()")
            .fetch_one(exec.connection())
            .await
            .expect("the session's id");

        Self {
            conn: PgConnection::connect(url).await.expect("connect"),
            pid,
        }
    }

    /// The statement the watched session ran last.
    pub(crate) async fn last_statement(&mut self) -> String {
        sqlx::query_scalar("SELECT query FROM pg_stat_activity WHERE pid = $1")
            .bind(self.pid)
            .fetch_one(&mut self.conn)
            .await
            .expect("the session is listed")
    }

    /// Whether the watched session waits for a lock.
    pub(crate) async fn waits_for_a_lock(&mut self) -> bool {
        sqlx::query_scalar(
            "SELECT wait_event_type IS NOT DISTINCT FROM 'Lock' FROM pg_stat_activity WHERE pid = $1",
        )
        .bind(self.pid)
        .fetch_one(&mut self.conn)
        .await
        .expect("the session is listed")
    }

    /// Takes or releases an advisory lock on the observer's own session.
    pub(crate) async fn advisory(&mut self, sql: &'static str) {
        sqlx::query(sql)
            .execute(&mut self.conn)
            .await
            .expect("the advisory lock statement runs");
    }
}
