//! Enum columns in checksums: the type's name and every label count.

use rupa_core::custom::{CustomType, EnumLabel, TypeName};
use rupa_core::schema::{ColumnDef, ColumnDefault, ColumnType, Table};
use rupa_core::{EnumValue, Value};

use super::plans::{assert_distinct_digests, plan_digest};
use super::*;

/// The state of a task, as a derived column type.
#[derive(rupa_macros::EnumValue)]
#[rupa(crate = rupa_core)]
#[enum_value(name = "state", rename_all = "lowercase")]
enum State {
    New,
    Done,
}

/// The type [`State`] has, spelled out.
static STATE: CustomType =
    CustomType::enumeration(&["new", "done"]).named(TypeName::new(None, "state", r#""state""#));

rupa_macros::table!(
    #[rupa(crate = rupa_core)]
    Tasks = "tasks" {
        #[id]
        state: State,
    }
);

/// Creates `tasks` with the one column `state` of the type `ty`.
fn tasks(ty: &'static CustomType) -> Plan {
    Plan::new().create_table(
        Table::named("tasks")
            .column(ColumnDef::new("state", ColumnType::Custom(ty)))
            .primary_key(["state"]),
    )
}

/// [`tasks`] whose state defaults to the label at `position`.
fn defaulted(position: u32) -> Plan {
    let default = Value::Enum(EnumLabel::new(&STATE, position));

    Plan::new().create_table(
        Table::named("tasks")
            .column(
                ColumnDef::new("state", ColumnType::Custom(&STATE))
                    .default(ColumnDefault::Value(default)),
            )
            .primary_key(["state"]),
    )
}

#[test]
fn a_derived_enum_has_the_checksum_of_the_type_it_describes() {
    let derived = plan_digest(|| Plan::new().create_table(Table::of::<Tasks>()));

    assert_eq!(State::New.label(), "new");
    assert_eq!(State::Done.label(), "done");
    assert_eq!(derived, plan_digest(|| tasks(&STATE)));
}

#[test]
fn a_name_and_every_label_change_the_checksum() {
    static UNNAMED: CustomType = CustomType::enumeration(&["new", "done"]);
    static ELSEWHERE: CustomType = CustomType::enumeration(&["new", "done"]).named(TypeName::new(
        Some("app"),
        "state",
        r#""app"."state""#,
    ));
    static RENAMED: CustomType = CustomType::enumeration(&["new", "finished"]);
    static REORDERED: CustomType = CustomType::enumeration(&["done", "new"]);
    static LONGER: CustomType = CustomType::enumeration(&["new", "done", "late"]);

    assert_distinct_digests(
        &[
            || tasks(&STATE),
            || tasks(&UNNAMED),
            || tasks(&ELSEWHERE),
            || tasks(&RENAMED),
            || tasks(&REORDERED),
            || tasks(&LONGER),
            || defaulted(0),
            || defaulted(1),
        ],
        "each part of an enum's type is checksummed",
    );
}
