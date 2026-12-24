//! Entity capabilities: which statements an entity's table supports.
//!
//! The `get`, `insert`, `update_columns` and `delete` options of
//! `#[entity(..)]` each emit one marker trait impl on the entity
//! ([`EntityCapabilities`]); `update` emits none. `insert` also makes the entity an insert shape
//! for itself (`Insertable<E> for E`: whole rows, generated columns skipped),
//! and `update` makes it an update shape for itself (`Updatable<E> for E`:
//! whole rows written back by id).
//!
//! The write-shape derives, `Insertable` and `Updatable`, are the
//! capabilities a separate value brings for an entity: on a companion struct
//! (`#[insertable(entity = User)] struct NewUser`) the impl is
//! `Insertable<User> for NewUser`, and every field is checked to exist on
//! `User` with the same type. A shape says what a write looks like;
//! inserting through one also needs the entity's `insert` capability. On an
//! entity itself, the derives are refused in favour of the flags.
//!
//! A shape may have type and const parameters. A field whose type mentions
//! one can't be checked where the shape is declared, so the impl bounds it
//! instead: its type must match the entity field of the same name, named
//! through the entity's `FieldColumn` projection. `NewUser<String>` and
//! `NewUser<&str>` are then both insert shapes of `User`, and
//! `NewUser<i64>` is refused where it is used, at the field.

mod from_entity;
mod granted;
mod own;
mod shape;
mod write;

pub(crate) use granted::{EntityCapabilities, OPTIONS};
pub use shape::{insertable, updatable};
pub(crate) use write::{
    BoundField, OptionField, bounded, encoded, id_check, ids_message, required_check, write_key_fn,
};
