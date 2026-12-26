//! What the tests of the suite share.

/// Registers the tables of the write cases on `$db`, a `MemoryDb`, and gives it
/// back.
macro_rules! register_cart {
    ($db:expr) => {
        $db.register::<rupa_conformance::Cart>()
            .register::<rupa_conformance::CartLine>()
            .register::<rupa_conformance::CartMark>()
            .register::<rupa_conformance::CartSlot>()
            .register::<rupa_conformance::CartOption>()
            .register::<rupa_conformance::CartCode>()
            .register::<rupa_conformance::CartAddress>()
            .register::<rupa_conformance::CartBuyer>()
            .register::<rupa_conformance::CartOrder>()
            .register::<rupa_conformance::CartCategory>()
            .foreign_keys::<rupa_conformance::CartBuyer>()
            .foreign_keys::<rupa_conformance::CartOrder>()
            .foreign_keys::<rupa_conformance::CartCategory>()
    };
}

pub(crate) use register_cart;
