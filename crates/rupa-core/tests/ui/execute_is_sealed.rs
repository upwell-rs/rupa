//! `Execute` is sealed: a foreign type cannot implement it.

use rupa_core::exec::Execute;
use rupa_core::sync::Executor;

/// A type that tries to implement the sealed `Execute`.
struct Mine;

impl<E: Executor + ?Sized> Execute<E, ()> for Mine {
    fn execute(self, _engine: &E) -> impl Sized {}
}

fn main() {}
