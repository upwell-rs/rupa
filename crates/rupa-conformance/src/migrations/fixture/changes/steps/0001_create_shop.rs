//! Create the customers and their orders.

use rupa::VarChar;

rupa::schema_change! {
    /// Creates the shop.
    pub CreateShop;

    up {
        /// What a customer pays.
        #[derive(PartialOrd)]
        create_type "tier" enum Tier {
            /// Nothing.
            Free,
            Paid,
        }
        /// Where an order is, which nothing keeps.
        create_type "stage" enum Stage { Early, Late }
        /// Who buys.
        #[derive(PartialOrd)]
        #[comment = "One row per customer"]
        create_table "customers" {
            #[id(generated)] id: i64,
            /// As on the invoice.
            #[comment = "Shown first"]
            name: VarChar<80>,
            tier: Tier,
            seen: set "tier",
            legacy: Option<i32>,
        }
        #[comment = "One row per order"]
        create_table "orders" {
            #[id(generated)] id: i64,
            #[column(references = "customers"."id", on_delete = cascade)] customer_id: i64,
            total: f64,
            open: bool,
            receipt: Option<Vec<u8>>,
        }
        create_table "scraps" { #[id] id: i64, }
        create_index "orders_open" on "orders" (open);
        create_unique_index "customers_name" on "customers" (name);
    }
}
