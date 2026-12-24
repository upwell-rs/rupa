//! Defaults `schema_change!` refuses, each at the default's tokens.

rupa::schema_change! {
    WrongWord;
    up { create_table "t" { #[column(default = CURRENT_TIMESTAMP)] at: chrono::NaiveDateTime } }
}

rupa::schema_change! {
    WrongLiteral;
    up { create_table "t" { #[column(default = 0)] count: i32 } }
}

rupa::schema_change! {
    WrongType;
    up { create_table "t" { #[column(name = "At", default = now)] at: Option<String> } }
}

fn main() {}
