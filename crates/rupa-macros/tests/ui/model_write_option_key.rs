//! An `Option` key of an inserted model, where the application supplies the
//! key.
use rupa::prelude::*;

/// A country, keyed by a code the application supplies.
#[derive(Entity)]
#[entity(table = "countries", insert)]
pub struct Country { #[id] pub code: String, pub name: String }

/// A `None` would be stored as NULL.
#[derive(Model)]
#[model(entity = Country, insert, update)]
pub struct NewCountry { #[id] code: Option<String>, name: String }

/// A parent that supplies another column does not supply the key.
#[derive(Model)]
#[model(entity = Country, insert(parent = name))]
pub struct NamedCountry { #[id] code: Option<String> }

/// `update` alone may keep the `Option`.
#[derive(Model)]
#[model(entity = Country, update)]
pub struct Rename { #[id] code: Option<String>, name: String }

/// A generic model is refused for the types it can't be inserted with.
#[derive(Model)]
#[model(entity = Country, insert, update)]
pub struct AnyCountry<C> { #[id] code: C, name: String }

fn inserts<M: Insertable<Country>>() {}

fn updates<M: Updatable<Country>>() {}

fn main() {
    inserts::<AnyCountry<String>>();
    updates::<AnyCountry<Option<String>>>();
    inserts::<AnyCountry<Option<String>>>();
}
