//! Steps on enums where the engine has no enum types: what they leave in the
//! columns, and what the runner is told to change.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::schema::{SchemaOp, TypeChange, TypeKind, TypeRef, ValuePosition};

use super::*;
use crate::fold::{Context, Mode};
use crate::{DatabaseColumnType, EnumColumnError, ValidationError};

mod columns;
#[cfg(feature = "schema")]
mod listed;
mod reach;

static STATUS: CustomType =
    CustomType::enumeration(&["new", "paid"]).named(TypeName::new(None, "status", r#""status""#));

static STATUSES: CustomType = CustomType::set(&STATUS);

const STATUS_REF: TypeRef = TypeRef::named("status");

const ORDERS: TableRef = TableRef::new("orders");

const PORTABLE: [Engine; 2] = [Engine::MySql, Engine::Sqlite];

fn status(name: &'static str) -> ColumnDef {
    ColumnDef::new(name, ColumnType::Custom(&STATUS))
}

/// The enum, and `orders (status, past)` of it and of a set of it.
fn typed() -> Plan {
    Plan::new().create_type(&STATUS).create_table(orders())
}

fn orders() -> Table {
    Table::at(ORDERS)
        .column(status("status"))
        .column(ColumnDef::new("past", ColumnType::Custom(&STATUSES)))
}

fn add(value: &'static str, position: ValuePosition) -> SchemaOp {
    SchemaOp::AlterType {
        ty: STATUS_REF,
        change: TypeChange::AddValue { value, position },
    }
}

fn rename(from: &'static str, to: &'static str) -> SchemaOp {
    SchemaOp::AlterType {
        ty: STATUS_REF,
        change: TypeChange::RenameValue { from, to },
    }
}

/// A plan of `steps`.
fn plan(steps: impl IntoIterator<Item = SchemaOp>) -> Plan {
    steps.into_iter().fold(Plan::new(), |plan, op| match op {
        SchemaOp::AlterType { ty, change } => plan.alter_type(ty, change),
        other => panic!("a change of a type: {other:?}"),
    })
}

/// How the columns of table `name` are declared.
fn declared(schema: &DatabaseSchema, name: &str) -> Vec<String> {
    table(schema, name)
        .columns
        .iter()
        .map(|column| column.declared.clone())
        .collect()
}

/// The state a check has once `plans` ran.
fn checked(engine: Engine, plans: &[Plan]) -> Context<usize> {
    let mut context = Context::new(engine, Mode::Check);

    for (index, plan) in plans.iter().enumerate() {
        context.plan(&index, plan, &[]).expect("the plans fold");
    }

    context
}

/// The columns `op` changes after `plans`, with their labels before and
/// after it.
fn changes(engine: Engine, plans: &[Plan], op: &SchemaOp) -> Vec<(String, String, String)> {
    checked(engine, plans)
        .enum_change(op)
        .expect("the columns can change")
        .expect("a change of an enum")
        .columns
        .into_iter()
        .map(|column| {
            (
                format!("{}.{}", column.table, column.column),
                column.before.join(" "),
                column.after.join(" "),
            )
        })
        .collect()
}
