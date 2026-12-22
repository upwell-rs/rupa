//! Steps on enums where the engine has no enum types: what they leave in the
//! columns, and what the runner is told to change.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::schema::{SchemaOp, TypeChange, TypeKind, TypeRef, ValuePosition};

use super::*;
use crate::fold::{Context, Mode};
use crate::{DatabaseColumnType, EnumColumnError, ValidationError};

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
        context.plan(&index, plan).expect("the plans fold");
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

#[test]
fn mysql_columns_follow_the_labels_and_the_type_isnt_reported() {
    let schema = fold(
        Engine::MySql,
        &[
            typed(),
            plan([
                add("draft", ValuePosition::Before("new")),
                rename("paid", "it's settled"),
            ]),
            Plan::new().create_table(Table::named("invoices").column(status("status"))),
        ],
    );
    let labels = "('draft','new','it''s settled')";

    assert_eq!(schema.types, []);
    assert_eq!(
        declared(&schema, "orders"),
        [format!("enum{labels}"), format!("set{labels}")]
    );
    assert_eq!(declared(&schema, "invoices"), [format!("enum{labels}")]);
    assert_eq!(
        table(&schema, "orders").columns[0].ty,
        DatabaseColumnType::Enum(["draft", "new", "it's settled"].map(str::to_owned).to_vec())
    );
}

#[test]
fn sqlite_columns_stay_as_they_are() {
    let steps = [add("draft", ValuePosition::Last), rename("new", "open")];
    let before = fold(Engine::Sqlite, &[typed()]);
    let after = fold(Engine::Sqlite, &[typed(), plan(steps)]);

    assert_eq!(after.types, []);
    assert_eq!(declared(&after, "orders"), declared(&before, "orders"));
}

#[test]
fn a_column_is_changed_whatever_the_check_isnt_sure_of() {
    let one = |column: &str| vec![column.to_owned()];
    let names = |engine, plans: &[Plan], op: &SchemaOp| -> Vec<String> {
        changes(engine, plans, op)
            .into_iter()
            .map(|(column, ..)| column)
            .collect()
    };
    let column = || Plan::new().create_table(Table::named("orders").column(status("status")));
    let created = || Plan::new().create_type(&STATUS);
    let step = rename("new", "open");
    let schema = SchemaOp::AlterType {
        ty: STATUS_REF.in_schema("public"),
        change: TypeChange::RenameValue {
            from: "new",
            to: "open",
        },
    };

    for engine in PORTABLE {
        assert_eq!(
            names(engine, &[column()], &step),
            one("orders.status"),
            "no step made the type on {engine:?}"
        );
        assert_eq!(
            names(
                engine,
                &[created(), column(), Plan::new().sql("SELECT 1")],
                &step
            ),
            one("orders.status"),
            "after a SQL step on {engine:?}"
        );
        assert_eq!(
            names(engine, &[created(), column()], &schema),
            one("orders.status"),
            "the type is named with a schema on {engine:?}"
        );
    }
}

#[test]
fn renaming_a_type_keeps_its_columns() {
    let renamed = Plan::new().rename_type(STATUS_REF, TypeKind::Enum, "state");
    let step = SchemaOp::AlterType {
        ty: TypeRef::named("state"),
        change: TypeChange::AddValue {
            value: "late",
            position: ValuePosition::Last,
        },
    };

    for engine in PORTABLE {
        assert_eq!(
            changes(engine, &[typed(), renamed.clone()], &step).len(),
            2,
            "{engine:?}"
        );
    }
}

#[test]
fn an_enum_drops_only_once_no_column_uses_it() {
    let dropped = || Plan::new().drop_type(STATUS_REF, TypeKind::Enum);
    let free = || Plan::new().drop_column(ORDERS, "status");

    for engine in PORTABLE {
        for created in [
            typed(),
            Plan::new().create_table(orders()).create_type(&STATUS),
        ] {
            assert_eq!(
                refusal(engine, &[created, dropped()]).to_string(),
                "2, step 1: type `status` is still used by column `status` of table `orders`",
                "{engine:?}"
            );
        }

        assert_eq!(
            columns(&fold(engine, &[typed(), free(), dropped()]), "orders"),
            ["past"],
            "{engine:?}"
        );
    }
}

#[test]
fn a_fold_gives_every_column_of_an_enum_its_labels_and_its_name() {
    let added = Table::named("invoices")
        .column(status("status"))
        .column(ColumnDef::new("past", ColumnType::Custom(&STATUSES)));
    let changed = plan([
        add("draft", ValuePosition::Before("new")),
        rename("paid", "settled"),
    ])
    .create_table(added);
    let renamed = Plan::new().rename_type(STATUS_REF, TypeKind::Enum, "state");
    let types = |schema: &DatabaseSchema, name| -> Vec<_> {
        table(schema, name)
            .columns
            .iter()
            .map(|column| column.ty.clone())
            .collect()
    };
    let labels = ["draft", "new", "settled"].map(str::to_owned).to_vec();

    let unnamed = [typed(), changed];
    let named = [&unnamed[..], &[renamed]].concat();

    for engine in [Engine::Postgres, Engine::MySql, Engine::Sqlite] {
        for (plans, name) in [(&unnamed[..], "status"), (&named, "state")] {
            let schema = fold(engine, plans);
            let one = match engine {
                Engine::MySql => DatabaseColumnType::Enum(labels.clone()),
                _ => DatabaseColumnType::Named {
                    schema: None,
                    name: name.to_owned(),
                },
            };
            let expected = [one, DatabaseColumnType::Set(labels.clone())];

            assert_eq!(types(&schema, "orders"), expected, "{engine:?}");
            assert_eq!(types(&schema, "invoices"), expected, "{engine:?}");
        }
    }
}

#[test]
fn a_label_cant_be_renamed_to_itself() {
    let step = || rename("new", "new");
    let unsure = [typed(), Plan::new().sql("SELECT 1")];

    for engine in [Engine::Postgres, Engine::MySql, Engine::Sqlite] {
        assert_eq!(
            refusal(engine, &[typed(), plan([step()])]).to_string(),
            "2, step 1: label `new` of type `status` exists already, created by 1",
            "{engine:?}"
        );
    }

    for engine in PORTABLE {
        let change = checked(engine, &unsure)
            .enum_change(&step())
            .expect("the columns can change")
            .expect("a change of an enum");

        checked(
            engine,
            &[&unsure[..], &[plan([step(), rename("new", "open")])]].concat(),
        );

        assert_eq!(change.rename, None, "{engine:?}");
        assert!(
            change.columns.iter().all(|own| own.before == own.after),
            "{engine:?}"
        );
    }
}

#[test]
fn a_column_without_the_label_a_step_names_is_refused_when_it_runs() {
    let error = checked(Engine::MySql, &[Plan::new().create_table(orders())])
        .enum_change(&rename("lost", "found"))
        .expect_err("the column lacks the label");

    let ValidationError::EnumColumn(error) = error else {
        panic!("a refused column: {error:?}");
    };

    assert_eq!(
        *error,
        EnumColumnError::Unknown {
            table: "orders".to_owned(),
            column: "status".to_owned(),
            label: "lost".to_owned()
        }
    );
}

#[test]
fn a_label_mysql_cant_store_is_refused_where_a_column_would_take_it() {
    for label in ["late ", "a,b", r"a\b"] {
        let step = || plan([add(label, ValuePosition::Last)]);

        assert!(
            matches!(
                *refusal(Engine::MySql, &[typed(), step()]).kind,
                FoldErrorKind::Render(_)
            ),
            "{label:?}"
        );

        fold(Engine::MySql, &[Plan::new().create_type(&STATUS), step()]);
        fold(Engine::Sqlite, &[typed(), step()]);
    }
}
