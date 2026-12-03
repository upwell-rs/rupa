//! Every way rupa runs a statement, in one program: both execution modes,
//! every handle a statement can run on, and the traits that tie them
//! together. Each step prints the handle's real type, so the output is also
//! a map of the types.
//!
//! - [`sync_mode`]: `rupa::sync` on SQLite (rusqlite): pool, checked-out
//!   connection, transaction, savepoint, streams, repositories.
//! - [`async_mode`]: `rupa::asynchronous` on SQLite (sqlx): the same with
//!   `.await`, plus `Blocking` for a sync driver behind the async traits.
//! - [`erased`]: executors chosen at run time: `BoxExecutor`, `BoxTx` and
//!   `Database`.
//! - [`generic`]: one function over `C: Connection` for all of the above.
//! - [`repositories`]: one `#[repository]` with every kind of method, run
//!   on rusqlite, sqlx and (when configured) the sync PostgreSQL driver.
//! - [`postgres`]: `SecureTx`, advisory locks and cursor batches, when
//!   `RUPA_EXAMPLE_POSTGRES_URL` is set.
//!
//! Run: `cargo run -p rupa-example-execution`

mod async_mode;
mod erased;
mod generic;
mod model;
mod postgres;
mod repositories;
mod sync_mode;

use std::path::PathBuf;

/// The example's error type: every section returns driver errors as is.
type Result<T, E = Box<dyn std::error::Error>> = std::result::Result<T, E>;

fn main() -> Result<()> {
    let scratch = Scratch::new()?;
    let runtime = tokio::runtime::Runtime::new()?;

    sync_mode::run(&scratch.url("sync"))?;
    runtime.block_on(async {
        async_mode::run(&scratch.url("async")).await?;
        erased::run(&scratch).await?;
        generic::run(&scratch).await
    })?;
    repositories::on_rusqlite(&scratch.url("tasks-rusqlite"))?;
    runtime.block_on(repositories::on_sqlx(&scratch.url("tasks-sqlx")))?;
    postgres::run_if_configured()?;

    Ok(())
}

/// A temporary directory for the SQLite files, removed when dropped. Files,
/// not `sqlite::memory:`, so a pool can hold more than one connection.
pub struct Scratch(PathBuf);

impl Scratch {
    /// Creates an empty directory under the system's temporary directory.
    fn new() -> Result<Self> {
        let dir = std::env::temp_dir().join(format!("rupa-execution-{}", std::process::id()));

        std::fs::create_dir_all(&dir)?;

        Ok(Self(dir))
    }

    /// A `sqlite:` URL for the database file `name`.
    pub fn url(&self, name: &str) -> String {
        format!("sqlite://{}", self.0.join(format!("{name}.db")).display())
    }
}

impl Drop for Scratch {
    fn drop(&mut self) {
        // Leftover files in the temporary directory are harmless.
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// Prints a section heading.
pub fn section(title: &str) {
    println!("\n== {title}");
}

/// Prints `label` and the type of `value`, without module paths:
/// `Tx<Box<Pooled<PooledConnection<SqliteManager>>>>`.
pub fn show<T: ?Sized>(label: &str, _value: &T) {
    let full = std::any::type_name::<T>();
    let mut short = String::with_capacity(full.len());
    let mut path = String::new();

    for c in full.chars() {
        if c.is_alphanumeric() || c == '_' || c == ':' {
            path.push(c);

            continue;
        }

        short.push_str(path.rsplit("::").next().unwrap_or_default());
        path.clear();
        short.push(c);
    }

    short.push_str(path.rsplit("::").next().unwrap_or_default());
    println!("  {label:<44} {short}");
}
