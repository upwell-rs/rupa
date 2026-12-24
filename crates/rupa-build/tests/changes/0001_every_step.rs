//! Every step and every kind of column type, for the comparison of the
//! macro's plan with the build script's.

use enumset::EnumSet;
use rupa::VarChar;
use rupa::core::__deps::{bytes, chrono, uuid};

rupa::schema_change! {
    pub EveryStep;

    up {
        /// How far an order is.
        #[derive(serde::Serialize)]
        create_type "app"."order_status" enum OrderStatus {
            New,
            /// Being packed.
            #[serde(rename = "packing")]
            #[enum_value(rename = "in-progress")]
            InProgress,
            Done = 5,
        }
        create_type "address" struct Address {
            /// With its number.
            street: Option<String>,
            #[composite(rename = "Status")] status: Option<OrderStatus>,
        }
        #[comment = "Everything"]
        create_table "app"."orders" {
            #[id(generated)] id: i64,
            #[column(references = "app"."people"."id", on_delete = cascade)] person_id: i64,
            #[column(references = "notes"."id", on_delete = set_null)] note_id: Option<i64>,
            #[column(references = "notes"."id")] other_id: Option<i32>,
            flag: bool,
            small: i16,
            single: f32,
            double: f64,
            text: String,
            #[comment = "Short"] short: VarChar<64>,
            bytes: Vec<u8>,
            blob: Option<bytes::Bytes>,
            bounded: rupa::VarBinary<16>,
            fixed: [u8; 32],
            #[column(default = "0")] price: rupa::Decimal<12, 2>,
            key: uuid::Uuid,
            #[column(default = verbatim("CURRENT_DATE"))] day: chrono::NaiveDate,
            time: chrono::NaiveTime,
            #[column(default = now)] at: chrono::NaiveDateTime,
            #[column(default = now)] zoned: Option<chrono::DateTime<chrono::Utc>>,
            json: rupa::Json<Vec<String>>,
            status: OrderStatus,
            address: Option<Address>,
            history: Vec<OrderStatus>,
            tags: EnumSet<OrderStatus>,
            labels: Vec<String>,
            named: type "app"."order_status",
            #[column(name = "Several")] several: set "app"."order_status",
        }
        create_table "pairs" { #[id] a: i64, #[id] b: i32 }
        create_unique_index "orders_note" on "app"."orders" (note_id, "Several");
        create_index "orders_day" on "app"."orders" (day);
        #[comment = "Texts"]
        alter_table "notes" {
            add slug: Option<String>;
            #[column(name = "Kind", default = "0")] add kind: i16;
            rename body to content;
            drop "old text";
        }
        add_unique "notes_slug" on "notes" (slug, "Kind");
        drop_index "notes_old" on "notes";
        rename_table "app"."orders" to "purchases";
        drop_table "scraps";
        transaction {
            alter_type "app"."order_status" {
                add value "sent";
                add value "paid" before "sent";
                add value "packed" after "paid";
                rename value "sent" to "shipped";
            }
        }
        alter_type "address" {
            add city: Option<String>;
            add kind: Option<type "app"."order_status">;
            rename street to road;
            change city: Option<i32>;
            drop kind;
        }
        rename_type enum "app"."order_status" to "status";
        drop_type struct "address";
        drop_type enum "app"."status";
        sql "UPDATE notes SET slug = lower(content)";
    }
}
