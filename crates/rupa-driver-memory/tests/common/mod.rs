//! What the tests of the suite share.

/// Registers the tables of a cart on `$db`, a `MemoryDb`, and gives it back.
macro_rules! register_cart {
    ($db:expr) => {
        $db.register::<rupa_conformance::Cart>()
            .register::<rupa_conformance::CartLine>()
            .register::<rupa_conformance::CartMark>()
            .register::<rupa_conformance::CartSlot>()
            .register::<rupa_conformance::CartOption>()
            .register::<rupa_conformance::CartCode>()
    };
}

pub(crate) use register_cart;
