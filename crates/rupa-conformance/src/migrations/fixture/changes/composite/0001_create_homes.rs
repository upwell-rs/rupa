//! Create and change composite types, which only PostgreSQL has.

use rupa::VarChar;

rupa::schema_change! {
    /// Creates the homes.
    pub CreateHomes;

    up {
        /// Where someone lives.
        #[derive(Eq)]
        create_type "address" struct Address {
            /// With its number.
            street: Option<String>,
            zip: Option<VarChar<10>>,
            floor: Option<i32>,
        }
        create_type "spare" struct Spare { count: Option<i32> }
        alter_type "address" {
            add city: Option<String>;
            rename street to road;
            change floor: Option<i64>;
            drop zip;
        }
        rename_type struct "address" to "place";
        create_table "homes" {
            #[id(generated)] id: i64,
            /// Where to.
            place: Option<type "place">,
        }
        drop_type struct "spare";
    }
}
