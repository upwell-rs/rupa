//! Create the codes, then make each unique in its scope, which SQLite
//! can't add to a table.

use rupa::VarChar;

rupa::schema_change! {
    /// Creates the codes.
    pub CreateCodes;

    up {
        create_table "codes" {
            #[id(generated)] id: i64,
            code: VarChar<20>,
            scope: i32,
        }
        add_unique "codes_scope" on "codes" (scope, code);
    }
}
