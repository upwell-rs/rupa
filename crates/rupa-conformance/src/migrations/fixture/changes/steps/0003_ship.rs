//! Ship the orders, in a transaction of their own.

rupa::schema_change! {
    /// Ships the purchases.
    pub Ship;

    up {
        /// Where a shipment is.
        create_type "state" enum State { Open, Closed }
        transaction {
            /// What left the house.
            #[entity(get, insert)]
            create_table "shipments" {
                #[id(generated)] id: i64,
                #[column(references = "purchases"."id")] purchase_id: i64,
                state: State,
            }
            create_index "shipments_state" on "shipments" (state);
        }
        alter_table "purchases" {
            add note: Option<String>;
        }
    }

    down {
        drop_table "shipments";
        alter_table "purchases" {
            drop note;
        }
        drop_type enum "state";
    }
}
