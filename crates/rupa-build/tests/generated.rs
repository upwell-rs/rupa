//! Compiles the source `rupa-build` generates, pinned in `tests/generated/`
//! by the crate's unit tests, against `rupa`.

#![allow(dead_code)]

#[allow(
    clippy::enum_variant_names,
    reason = "every migration of the fixture is about notes"
)]
mod catalog {
    use rupa::migrate as __rupa_migrate;

    include!("generated/catalog.rs");
}

mod columns {
    use rupa as __rupa;

    include!("generated/schema_columns.rs");
}

mod keys {
    use rupa as __rupa;

    include!("generated/schema_keys.rs");
}

mod markers {
    use rupa as __rupa;

    include!("generated/schema_markers.rs");
}

mod options {
    use rupa as __rupa;

    include!("generated/schema_options.rs");
}

mod types {
    use rupa as __rupa;

    include!("generated/schema_types.rs");
}

mod mysql_types {
    use rupa as __rupa;

    include!("generated/schema_mysql_types.rs");
}

/// The application's enum the pinned `schema_types` uses for
/// `sales.priority`, whose labels it checks at compile time.
#[derive(rupa::EnumValue, Debug, Clone, Copy, PartialEq, Eq)]
#[enum_value(schema = "sales", name = "priority", rename_all = "lowercase")]
pub enum Priority {
    Low,
    High,
}

/// An application's insert shape for the generated `Files`, lending its
/// bytes where the entity holds `Bytes`.
#[derive(rupa::Insertable)]
#[insertable(entity = columns::Files)]
struct NewFile<'a> {
    name: &'a str,
    body: &'a [u8],
}

#[test]
fn the_pinned_catalog_validates() {
    let catalog = catalog::catalog().expect("the catalog is valid");

    assert_eq!(catalog.entries().len(), 3);
}

#[test]
fn an_insert_shape_lends_bytes_to_a_generated_bytes_column() {
    use rupa::Insertable;

    let body = [1_u8, 2, 3];
    let file = NewFile {
        name: "a.txt",
        body: &body,
    };

    assert_eq!(
        <NewFile<'_> as Insertable<columns::Files>>::INSERT_COLUMNS,
        ["name", "body"]
    );
    assert_eq!(file.insert_values().count(), 2);
}
