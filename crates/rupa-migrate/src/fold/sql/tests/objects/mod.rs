//! Tests of what has a name beside tables and types: that it is carried until
//! a migration drops it, and what is refused because of it.

mod cascades;
mod doubts;
mod events;
mod given;
mod kinds;
mod moves;
mod queries;
mod reads;
mod refused;
mod routines;
mod triggers;
mod users;

use super::check::{check_on, scripts};
use super::fold_on;
use crate::fold::Context;
use crate::{DatabaseSchema, Engine};

/// Every engine.
const ENGINES: [Engine; 3] = [Engine::Postgres, Engine::MySql, Engine::Sqlite];

/// What `migrations` of `engine` leave behind beside tables and types.
fn objects(engine: Engine, migrations: &[&'static str]) -> Vec<String> {
    fold_on(engine, migrations)
        .unwrap_or_else(|error| panic!("{migrations:?}: {error}"))
        .objects
        .iter()
        .map(ToString::to_string)
        .collect()
}

/// Whether `schema` has something called `name` beside tables and types.
fn leaves(schema: &DatabaseSchema, name: &str) -> bool {
    schema.objects.iter().any(|own| own.name == name)
}

/// Checks that a check of `migrations`, all of which `engine` runs, refuses
/// none, and gives what it has made of them.
fn assert_passes(engine: Engine, migrations: &[&'static str]) -> Context<usize> {
    check_on(engine, &scripts(migrations))
        .unwrap_or_else(|refused| panic!("{engine:?}, {migrations:?}: {refused}"))
}

/// Checks that neither a fold nor a check of `migrations` refuses any, and
/// that the check knows every name.
fn assert_runs(engine: Engine, migrations: &[&'static str]) {
    let checked = assert_passes(engine, migrations);

    if let Err(refused) = fold_on(engine, migrations) {
        panic!("{engine:?}, {migrations:?}: {refused}");
    }

    assert_eq!(checked.unknown, [], "{engine:?}, {migrations:?}");
}

/// Checks that both a fold and a check of `migrations`, each named by its
/// position, refuse the last as `expected`.
fn assert_refused(engine: Engine, migrations: &[&'static str], expected: &str) {
    let folded = match fold_on(engine, migrations) {
        Ok(schema) => panic!("{engine:?}, {migrations:?} folds: {schema:?}"),
        Err(refused) => refused,
    };
    let checked = match check_on(engine, &scripts(migrations)) {
        Ok(_) => panic!("{engine:?}, {migrations:?} pass the check"),
        Err(refused) => refused,
    };

    assert_eq!(folded.migration, migrations.len().to_string());
    assert_eq!(
        folded.kind.to_string(),
        expected,
        "{engine:?}, {migrations:?}"
    );
    assert_eq!(checked.to_string(), expected, "{engine:?}, {migrations:?}");
}
