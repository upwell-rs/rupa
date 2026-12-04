//! A body that releases the advisory lock the runner holds: the check
//! before commit refuses to record it, and the session is poisoned.

use rupa::Execute as _;
use rupa::migrate::asynchronous::Session;
use rupa::migrate::{Catalog, StateError, VersionScheme};
use rupa_conformance::migrations::asynchronous::{Harness, Target};
use rupa_conformance::migrations::fixture::body;
use rupa_driver_tokio_postgres::PgError;

use super::Pg;

pub(super) fn run(pg: &mut Pg) {
    pg.reset();
    eprintln!("postgres async migrations lost_advisory_lock_poisons_instead_of_committing");
    lost_advisory_lock_poisons_instead_of_committing(pg);
}

fn lost_advisory_lock_poisons_instead_of_committing(pg: &mut Pg) {
    let entries = [body(
        "1",
        "CREATE TABLE marker(id INTEGER); DO $$ BEGIN PERFORM pg_advisory_unlock_all(); END $$;",
    )];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &entries).expect("valid catalog");

    let mut session = pg.connect();
    let applied = pg.block_on(session.apply(&catalog));
    let reused = pg.block_on(
        rupa::raw()
            .sql("SELECT 1")
            .execute::<u64>()
            .execute(&session),
    );

    assert!(
        applied.is_err(),
        "opaque bodies pass the grammar, the lock check refuses completion"
    );
    assert!(
        matches!(reused, Err(PgError::Migration(StateError::Poisoned))),
        "the session that lost its lock refuses further use: {reused:?}"
    );
    assert!(!pg.table_exists("marker"), "the artifact rolled back");
    assert_eq!(
        pg.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'up' AND status = 'applied'"),
        0
    );
    assert_eq!(
        pg.count("SELECT count(*) FROM _rupa_migrations WHERE kind = 'up' AND status = 'running'"),
        1
    );
}
