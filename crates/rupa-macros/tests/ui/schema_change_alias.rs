//! A type that is another column type than its name says.

type NaiveDate = Option<chrono::NaiveDate>;

mod wide {
    pub type I32 = i64;
    pub use I32 as i32;
}

rupa::schema_change! {
    Misleading;

    up {
        create_table "t" {
            #[id] id: i64,
            count: wide::i32,
            day: NaiveDate,
            hours: Vec<wide::i32>,
        }
    }
}

rupa::schema_change! {
    Unresolved;

    up { create_table "t" { #[id] id: Uuid } }
}

impl rupa::migrate::MigrationInfo for Misleading {
    fn info(&self) -> &'static rupa::migrate::Metadata {
        unimplemented!()
    }
}

impl rupa::migrate::MigrationInfo for Unresolved {
    fn info(&self) -> &'static rupa::migrate::Metadata {
        unimplemented!()
    }
}

fn main() {}
