//! What each dialect can do, known statically and at run time.

use rupa_core::Dialect;
use rupa_core::dialect::{
    Capability, DialectId, DynDialect, Postgres, Supports, capabilities_of, caps,
};

fn needs_ilike<D: Supports<caps::Ilike>>(d: &D) -> DialectId {
    d.id()
}

#[test]
fn static_and_runtime_capabilities_agree() {
    assert_eq!(needs_ilike(&Postgres), DialectId::Postgres);
    for cap in Postgres::CAPABILITIES {
        assert!(Postgres.supports(*cap));
        assert!(DynDialect::new(DialectId::Postgres).supports(*cap));
    }

    assert_eq!(capabilities_of(DialectId::Postgres), Postgres::CAPABILITIES);
    assert!(!DynDialect::new(DialectId::MySql).supports(Capability::Ilike));
    let dynamic: &dyn Dialect = &DynDialect::new(DialectId::Postgres);
    assert_eq!(dynamic.id(), DialectId::Postgres);
}
