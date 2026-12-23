//! Change the shop with every step on a table and on an enum.

use rupa::VarChar;

rupa::schema_change! {
    /// Changes what the shop keeps.
    pub ChangeShop;

    up {
        #[comment = "Everyone who bought"]
        #[must_use]
        alter_table "customers" {
            /// Where to write.
            #[allow(missing_docs)]
            add email: Option<VarChar<120>>;
            #[column(default = "0")]
            #[comment = "Since the start"]
            add visits: i32;
            rename name to full_name;
            drop legacy;
        }
        create_table "lines" {
            #[id(generated)] id: i64,
            #[column(references = "orders"."id")] order_id: i64,
            quantity: i32,
        }
        drop_index "orders_open" on "orders";
        rename_table "orders" to "purchases";
        drop_table "scraps";
        transaction {
            alter_type "tier" {
                add value "Trial" before "Free";
                add value "Partner" after "Paid";
                rename value "Paid" to "Plus";
            }
        }
        sql "UPDATE customers SET tier = 'Trial' WHERE visits = 0";
        sql "CREATE INDEX purchases_total ON purchases (total)";
        rename_type enum "tier" to "level";
        drop_type enum "stage";
    }
}
