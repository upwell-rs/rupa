//! Sets of `schema_change!` migrations, which together take every step the
//! macro has. The schema generator's tests generate from the same files.

#[path = "steps/0002_change_shop.rs"]
mod change_shop;
#[path = "unique/0001_create_codes.rs"]
mod create_codes;
#[path = "composite/0001_create_homes.rs"]
mod create_homes;
#[path = "steps/0001_create_shop.rs"]
mod create_shop;
mod sets;
#[path = "steps/0003_ship.rs"]
mod ship;

pub use sets::{Change, Written, changes};
