//! Scenarios of types, enums above all, and the columns of them.

use rupa::DialectId;
use rupa::core::custom::{CustomType, TypeName};
use rupa::core::ir::TableRef;
use rupa::migrate::Plan;
use rupa::migrate::schema::{
    ColumnDef, ColumnType, Table, TypeChange, TypeKind, TypeRef, ValuePosition,
};

use DialectId::{MySql, Postgres, Sqlite};

use super::Scenario;
use super::tables::{NOTES, USERS, graded, id, notes};

const MOOD: TypeRef = TypeRef::named("mood");

static MOOD_TYPE: CustomType =
    CustomType::enumeration(&["fine"]).named(TypeName::new(None, "mood", r#""mood""#));

pub(super) const SCENARIOS: &[Scenario] = &[
    Scenario {
        name: "a type is dropped after a SQL step dropped its column",
        dialects: &[Postgres, MySql, Sqlite],
        plans: &[
            || {
                Plan::new()
                    .create_type(&MOOD_TYPE)
                    .create_table(of_a_mood(USERS))
            },
            || Plan::new().sql("ALTER TABLE users DROP COLUMN mood"),
            || Plan::new().drop_type(MOOD, TypeKind::Enum),
        ],
        folds: false,
    },
    Scenario {
        name: "a type goes by a name with and without its schema",
        dialects: &[Postgres, MySql, Sqlite],
        plans: &[
            || Plan::new().create_type(&MOOD_TYPE),
            || Plan::new().drop_type(MOOD.in_schema("public"), TypeKind::Enum),
            || Plan::new().create_type(&MOOD_TYPE),
            || {
                Plan::new()
                    .rename_type(MOOD.in_schema("public"), TypeKind::Enum, "temper")
                    .drop_type(TypeRef::named("temper"), TypeKind::Enum)
            },
            || Plan::new().create_type(&MOOD_TYPE),
        ],
        folds: false,
    },
    Scenario {
        name: "an enum changes while its columns are made, moved and dropped",
        dialects: &[Postgres, MySql, Sqlite],
        plans: &[
            || {
                Plan::new()
                    .create_type(&MOOD_TYPE)
                    .create_table(of_a_mood(USERS))
                    .create_table(graded(NOTES).column(mood()))
            },
            || add_mood("it's bad", ValuePosition::Before("fine")),
            || {
                Plan::new()
                    .rename_table(USERS, "people")
                    .rename_column(TableRef::new("people"), "mood", "temper")
                    .drop_column(NOTES, "mood")
            },
            || {
                rename_mood("fine", "good")
                    .create_table(of_a_mood(USERS))
                    .add_column_to(NOTES, mood())
            },
            || Plan::new().rename_type(MOOD, TypeKind::Enum, "temper"),
            || {
                Plan::new()
                    .drop_table(TableRef::new("people"))
                    .drop_table(USERS)
                    .drop_column(NOTES, "mood")
                    .drop_type(TypeRef::named("temper"), TypeKind::Enum)
            },
            || {
                Plan::new()
                    .create_type(&MOOD_TYPE)
                    .create_table(of_a_mood(USERS))
            },
        ],
        folds: true,
    },
    Scenario {
        name: "a table of an enum is dropped and made again by SQL steps",
        dialects: &[MySql, Sqlite],
        plans: &[
            || {
                Plan::new()
                    .create_type(&MOOD_TYPE)
                    .create_table(of_a_mood(USERS))
            },
            || Plan::new().sql("ALTER TABLE users ADD COLUMN extra INT"),
            || add_mood("bad", ValuePosition::Last),
            || Plan::new().sql("DROP TABLE users"),
            || Plan::new().drop_type(MOOD, TypeKind::Enum),
            || {
                Plan::new()
                    .create_type(&MOOD_TYPE)
                    .create_table(of_a_mood(USERS))
            },
            || add_mood("bad", ValuePosition::Last),
        ],
        folds: false,
    },
    Scenario {
        name: "a type no step made is dropped where the engine has no types",
        dialects: &[MySql, Sqlite],
        plans: &[notes, || {
            Plan::new()
                .rename_type(MOOD, TypeKind::Enum, "temper")
                .drop_type(TypeRef::named("temper"), TypeKind::Enum)
                .drop_type(MOOD, TypeKind::Enum)
        }],
        folds: false,
    },
    Scenario {
        name: "a renamed type a SQL step made is renamed for its columns",
        dialects: &[Postgres],
        plans: &[
            mood_by_sql,
            moody,
            || {
                Plan::new()
                    .rename_type(MOOD, TypeKind::Enum, "temper")
                    .create_type(&MOOD_TYPE)
            },
            || {
                Plan::new().drop_type(MOOD, TypeKind::Enum).rename_type(
                    TypeRef::named("temper"),
                    TypeKind::Enum,
                    "mood",
                )
            },
        ],
        folds: false,
    },
    Scenario {
        name: "a type a SQL step made goes by a name with and without its schema",
        dialects: &[Postgres],
        plans: &[
            mood_by_sql,
            moody,
            || {
                Plan::new()
                    .rename_type(MOOD.in_schema("public"), TypeKind::Enum, "temper")
                    .create_type(&MOOD_TYPE)
            },
            || Plan::new().drop_type(MOOD, TypeKind::Enum),
        ],
        folds: false,
    },
];

fn mood_by_sql() -> Plan {
    Plan::new().sql("CREATE TYPE mood AS ENUM ('fine')")
}

/// Table `at`, each row of a mood.
fn of_a_mood(at: TableRef) -> Table {
    Table::at(at)
        .column(id())
        .column(mood())
        .primary_key(["id"])
}

fn mood() -> ColumnDef {
    ColumnDef::new("mood", ColumnType::Custom(&MOOD_TYPE)).nullable()
}

fn add_mood(value: &'static str, position: ValuePosition) -> Plan {
    Plan::new().alter_type(MOOD, TypeChange::AddValue { value, position })
}

fn rename_mood(from: &'static str, to: &'static str) -> Plan {
    Plan::new().alter_type(MOOD, TypeChange::RenameValue { from, to })
}

fn moody() -> Plan {
    Plan::new().create_table(of_a_mood(USERS))
}
