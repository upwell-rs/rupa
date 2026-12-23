//! Types a migration creates, uses and changes.

use enumset::{EnumSet, EnumSetType};
use rupa::migrate::Plan;
use rupa::migrate::schema::{
    ColumnDef, ColumnType, Table, TypeChange, TypeKind, TypeRef, ValuePosition,
};
use rupa::{Composite, EnumValue};

use crate::support::{Written, assert_same, info};

rupa::schema_change! {
    CreateOrders;

    up {
        create_type "order_status" enum OrderStatus {
            New,
            #[enum_value(rename = "in-progress")] InProgress,
            Done = 5,
        }
        create_type "app"."address" struct Address {
            street: Option<String>,
            #[composite(rename = "Status")] status: Option<OrderStatus>,
        }
        create_table "orders" {
            #[id] id: i64,
            status: OrderStatus,
            before: Option<OrderStatus>,
            address: Option<Address>,
            history: Vec<OrderStatus>,
            tags: EnumSet<OrderStatus>,
        }
    }

    down {
        drop_table "orders";
        drop_type struct "app"."address";
        drop_type enum "order_status";
    }
}

rupa::schema_change! {
    ChangeTypes;

    up {
        alter_type "order_status" {
            add value "sent";
            add value "paid" before "sent";
            add value "packed" after "paid";
            rename value "sent" to "shipped";
        }
        alter_type "app"."address" {
            add city: Option<String>;
            add kind: Option<type "order_status">;
            rename street to road;
            change city: Option<i32>;
            drop kind;
        }
        rename_type enum "order_status" to "status";
    }
}

info!(CreateOrders, ChangeTypes);

/// The enum as an application declares it.
#[derive(Debug, EnumSetType, EnumValue)]
#[enum_value(name = "order_status")]
enum Status {
    New,
    #[enum_value(rename = "in-progress")]
    InProgress,
    Done = 5,
}

/// The composite as an application declares it.
#[derive(Debug, Clone, PartialEq, Composite)]
#[composite(name = "address", schema = "app")]
struct Place {
    street: Option<String>,
    #[composite(rename = "Status")]
    status: Option<Status>,
}

const STATUS: TypeRef = TypeRef::named("order_status");
const ADDRESS: TypeRef = TypeRef::named("address").in_schema("app");

#[test]
fn types_are_created_and_used_in_one_migration() {
    let table = Table::named("orders")
        .column(ColumnDef::typed::<i64>("id"))
        .column(ColumnDef::typed::<Status>("status"))
        .column(ColumnDef::typed::<Option<Status>>("before"))
        .column(ColumnDef::typed::<Option<Place>>("address"))
        .column(ColumnDef::typed::<Vec<Status>>("history"))
        .column(ColumnDef::typed::<EnumSet<Status>>("tags"))
        .primary_key(["id"]);
    let up = Plan::new()
        .create_type(Status::TYPE)
        .create_type(Place::TYPE)
        .create_table(table);
    let down = Plan::new()
        .drop_table(rupa::core::ir::TableRef::new("orders"))
        .drop_type(ADDRESS, TypeKind::Composite)
        .drop_type(STATUS, TypeKind::Enum);

    assert_same(CreateOrders, Written::new(up).down(down));
}

#[test]
fn a_type_is_altered_one_operation_per_change() {
    static BY_NAME: rupa::core::custom::CustomType = rupa::core::custom::CustomType::by_name(
        rupa::core::custom::TypeName::new(None, "order_status", r#""order_status""#),
    );

    let value = |value, position| TypeChange::AddValue { value, position };
    let up = Plan::new()
        .alter_type(STATUS, value("sent", ValuePosition::Last))
        .alter_type(STATUS, value("paid", ValuePosition::Before("sent")))
        .alter_type(STATUS, value("packed", ValuePosition::After("paid")))
        .alter_type(
            STATUS,
            TypeChange::RenameValue {
                from: "sent",
                to: "shipped",
            },
        )
        .alter_type(
            ADDRESS,
            TypeChange::AddAttribute {
                name: "city",
                ty: ColumnType::Text,
            },
        )
        .alter_type(
            ADDRESS,
            TypeChange::AddAttribute {
                name: "kind",
                ty: ColumnType::Custom(&BY_NAME),
            },
        )
        .alter_type(
            ADDRESS,
            TypeChange::RenameAttribute {
                from: "street",
                to: "road",
            },
        )
        .alter_type(
            ADDRESS,
            TypeChange::AlterAttribute {
                name: "city",
                ty: ColumnType::Int,
            },
        )
        .alter_type(ADDRESS, TypeChange::DropAttribute { name: "kind" })
        .rename_type(STATUS, TypeKind::Enum, "status");

    assert_same(ChangeTypes, Written::new(up));
}
