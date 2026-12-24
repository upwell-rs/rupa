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

rupa::schema_change! {
    NoSql;
    up { create_table "t" { #[column(default = verbatim)] at: chrono::NaiveDateTime } }
}

rupa::schema_change! {
    NotQuoted;
    up { create_table "t" { #[column(default = verbatim(CURRENT_TIMESTAMP))] at: chrono::NaiveDateTime } }
}

rupa::schema_change! {
    TooMuch;
    up { create_table "t" { #[column(default = verbatim("CURRENT_TIMESTAMP", 6))] at: chrono::NaiveDateTime } }
}

fn main() {}
