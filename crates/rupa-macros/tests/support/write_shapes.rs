//! Whether a type is a write shape of an entity, answered at compile time.

#![allow(dead_code, reason = "each test binary uses a part of it")]

use std::marker::PhantomData;

use rupa::prelude::*;
use rupa::{Insertable, Updatable};

/// The answer of the type-level questions the tests ask, for a type that does
/// not have what is asked for: an inherent constant of the same name wins
/// where it does.
pub trait Otherwise {
    const ANSWER: bool = false;
}

/// Whether `T` is an insert shape of `E`: the inherent constant when it is,
/// and otherwise that of [`Otherwise`].
pub struct Inserts<T, E>(PhantomData<(T, E)>);

impl<T, E> Otherwise for Inserts<T, E> {}

impl<E: Relation, T: Insertable<E>> Inserts<T, E> {
    pub const ANSWER: bool = true;
}

/// Whether `T` is an update shape of `E`, as [`Inserts`] tells for inserts.
pub struct Updates<T, E>(PhantomData<(T, E)>);

impl<T, E> Otherwise for Updates<T, E> {}

impl<E: Relation, T: Updatable<E>> Updates<T, E> {
    pub const ANSWER: bool = true;
}
