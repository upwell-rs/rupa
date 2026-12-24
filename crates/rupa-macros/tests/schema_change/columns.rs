//! The types of columns.

use rupa::core::custom::{CustomType, TypeName};
use rupa::migrate::Plan;
use rupa::migrate::schema::{ColumnDef, ColumnType, Table};
use rupa::{Json, VarBinary, VarChar};

use crate::support::{Written, assert_same, info};

/// A document of a JSON column.
#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct Prefs {
    dark: bool,
}

rupa::schema_change! {
    EveryType;

    up {
        create_table "types" {
            #[id] id: i64,
            yes: bool,
            small: Option<i16>,
            int: i32,
            real: f32,
            double: Option<f64>,
            text: String,
            short: VarChar<8>,
            blob: Vec<u8>,
            short_blob: Option<VarBinary<9>>,
            hash: [u8; 32],
            day: chrono::NaiveDate,
            hour: chrono::NaiveTime,
            local: chrono::NaiveDateTime,
            at: chrono::DateTime<chrono::Utc>,
            json: Json<Prefs>,
            #[column(json)] prefs: Prefs,
            #[column(json)] maybe: Option<Prefs>,
            numbers: Vec<i32>,
            words: std::option::Option<std::vec::Vec<VarChar<8>>>,
            status: type "order_status",
            other: Option<type "app"."Other">,
            tags: set "order_status",
        }
    }
}

rupa::schema_change! {
    #[rupa(crate = ::rupa)]
    OtherRoot;

    up {
        alter_table "types" { add r#type: Option<set "app"."Other">; }
    }
}

info!(EveryType, OtherRoot);

static STATUS: CustomType =
    CustomType::by_name(TypeName::new(None, "order_status", r#""order_status""#));
static STATUSES: CustomType = CustomType::set(&STATUS);
static OTHER: CustomType =
    CustomType::by_name(TypeName::new(Some("app"), "Other", r#""app"."Other""#));
static OTHERS: CustomType = CustomType::set(&OTHER);

#[test]
fn a_column_has_the_type_it_is_written_with() {
    let table = Table::named("types")
        .column(ColumnDef::typed::<i64>("id"))
        .column(ColumnDef::typed::<bool>("yes"))
        .column(ColumnDef::typed::<Option<i16>>("small"))
        .column(ColumnDef::typed::<i32>("int"))
        .column(ColumnDef::typed::<f32>("real"))
        .column(ColumnDef::typed::<Option<f64>>("double"))
        .column(ColumnDef::typed::<String>("text"))
        .column(ColumnDef::typed::<VarChar<8>>("short"))
        .column(ColumnDef::typed::<Vec<u8>>("blob"))
        .column(ColumnDef::typed::<Option<VarBinary<9>>>("short_blob"))
        .column(ColumnDef::typed::<[u8; 32]>("hash"))
        .column(ColumnDef::typed::<chrono::NaiveDate>("day"))
        .column(ColumnDef::typed::<chrono::NaiveTime>("hour"))
        .column(ColumnDef::typed::<chrono::NaiveDateTime>("local"))
        .column(ColumnDef::typed::<chrono::DateTime<chrono::Utc>>("at"))
        .column(ColumnDef::new("json", ColumnType::Json))
        .column(ColumnDef::new("prefs", ColumnType::Json))
        .column(ColumnDef::new("maybe", ColumnType::Json).nullable())
        .column(ColumnDef::typed::<Vec<i32>>("numbers"))
        .column(ColumnDef::typed::<Option<Vec<VarChar<8>>>>("words"))
        .column(ColumnDef::new("status", ColumnType::Custom(&STATUS)))
        .column(ColumnDef::new("other", ColumnType::Custom(&OTHER)).nullable())
        .column(ColumnDef::new("tags", ColumnType::Custom(&STATUSES)))
        .primary_key(["id"]);

    assert_same(EveryType, Written::new(Plan::new().create_table(table)));
}

#[test]
fn a_raw_name_loses_its_prefix() {
    let column = ColumnDef::new("type", ColumnType::Custom(&OTHERS)).nullable();
    let up = Plan::new().add_column_to(rupa::core::ir::TableRef::new("types"), column);

    assert_same(OtherRoot, Written::new(up));
}
