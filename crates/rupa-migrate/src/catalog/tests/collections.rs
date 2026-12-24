//! Array and set columns in checksums: an array counts its element, a set
//! its enum, and a `Vec` not marked `#[column(json)]` is an array, never a
//! document.

use rupa_core::SqlType;
use rupa_core::custom::{CustomType, TypeName};
use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ColumnType, Table};

use super::plans::{assert_distinct_digests, plan_digest};
use super::*;

rupa_macros::table!(
    /// Text arrays, required and nullable.
    #[rupa(crate = rupa_core)]
    Tagged = "documents" {
        #[id]
        id: i64,
        body: Vec<String>,
        previous: Option<Vec<String>>,
    }
);

static TEXTS: CustomType = CustomType::array(SqlType::Text, ColumnType::Text);
static COUNTS: CustomType = CustomType::array(SqlType::I32, ColumnType::Int);
static BIGS: CustomType = CustomType::array(SqlType::I64, ColumnType::BigInt);
static STATE: CustomType =
    CustomType::enumeration(&["new", "done"]).named(TypeName::new(None, "state", r#""state""#));
static PHASE: CustomType =
    CustomType::enumeration(&["new", "done"]).named(TypeName::new(None, "phase", r#""phase""#));
static STATES: CustomType = CustomType::set(&STATE);
static PHASES: CustomType = CustomType::set(&PHASE);

/// `documents` with the columns `body` and `previous` of `ty`.
fn documents(ty: ColumnType) -> Table {
    Table::at(TableRef::new("documents"))
        .column(ColumnDef::new("id", ColumnType::BigInt))
        .column(ColumnDef::new("body", ty))
        .column(ColumnDef::new("previous", ty).nullable())
        .primary_key(["id"])
}

/// Creates `tasks` with the one column `state` of the type `ty`.
fn tasks(ty: &'static CustomType) -> Plan {
    Plan::new()
        .create_table(Table::named("tasks").column(ColumnDef::new("state", ColumnType::Custom(ty))))
}

#[test]
fn an_unmarked_vec_is_an_array_column() {
    let typed = plan_digest(|| Plan::new().create_table(Table::of::<Tagged>()));

    assert_eq!(Table::of::<Tagged>(), documents(ColumnType::Custom(&TEXTS)));
    assert_eq!(
        typed,
        plan_digest(|| Plan::new().create_table(documents(ColumnType::Custom(&TEXTS))))
    );
    assert_ne!(
        typed,
        plan_digest(|| Plan::new().create_table(documents(ColumnType::Json)))
    );
}

#[test]
fn an_arrays_element_and_a_sets_enum_count() {
    assert_distinct_digests(
        &[
            || tasks(&TEXTS),
            || tasks(&COUNTS),
            || tasks(&BIGS),
            || tasks(&STATE),
            || tasks(&STATES),
            || tasks(&PHASES),
        ],
        "an array of another element or a set of another enum is another column",
    );
}
