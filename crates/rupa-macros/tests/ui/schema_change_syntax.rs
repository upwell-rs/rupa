//! What `schema_change!` refuses, each at the author's tokens.

rupa::schema_change! { UnknownStep; up { create_view "v"; } }

rupa::schema_change! { UnknownType; up { create_table "t" { #[id] id: u64 } } }

rupa::schema_change! { UnknownInOption; up { alter_table "t" { add a: Option<Label>; } } }

rupa::schema_change! { WrongAttribute; up { create_table "t" { #[column(scalar)] id: i64 } } }

rupa::schema_change! { WrongPlace; up { #[serde(default)] drop_table "t"; } }

rupa::schema_change! { WrongCapability; up { #[entity(table = "t")] create_table "t" { id: i64 } } }

rupa::schema_change! {
    AttributeInDown;
    up { drop_table "t"; }
    down { #[derive(Debug)] create_table "t" { id: i64 } }
}

rupa::schema_change! {
    TransactionInDown;
    up { drop_table "t"; }
    down { transaction { sql "SELECT 1"; } }
}

rupa::schema_change! { Nested; up { transaction { transaction { sql "SELECT 1"; } } } }

rupa::schema_change! { NoUp; down { drop_table "t"; } }

rupa::schema_change! { DocPath; up { #[doc = include_str!("t.md")] create_table "t" { id: i64 } } }

rupa::schema_change! { DocAttributeOnStep; up { #[doc(hidden)] drop_table "t"; } }

rupa::schema_change! { OtherName; up { #[enum_value(schema = "s")] create_type "t" enum T { A } } }

rupa::schema_change! { Twice; up { create_table "t" { #[column(name = "a", name = "b")] a: i64 } } }

fn main() {}
