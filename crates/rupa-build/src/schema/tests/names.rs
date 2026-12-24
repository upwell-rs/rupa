//! Rust names made from database names.

use crate::schema::names::{field_name, type_name};

#[test]
fn tables_become_pascal_case_types() {
    let cases = [
        ("notes", Some("Notes")),
        ("order_lines", Some("OrderLines")),
        ("OrderLines", Some("OrderLines")),
        ("ORDER_LINES", Some("OrderLines")),
        ("HTTPLog", Some("HttpLog")),
        ("People Records", Some("PeopleRecords")),
        ("v2_items", Some("V2Items")),
        ("self", None),
        ("2fa", None),
        ("--", None),
    ];

    for (table, expected) in cases {
        assert_eq!(type_name(table).as_deref(), expected, "{table:?}");
    }
}

#[test]
fn columns_become_snake_case_fields() {
    let cases = [
        ("title", Some("title")),
        ("CreatedAt", Some("created_at")),
        ("createdAt", Some("created_at")),
        ("HTTPStatus", Some("http_status")),
        ("first name", Some("first_name")),
        ("2fa", Some("_2fa")),
        ("type", Some("r#type")),
        ("match", Some("r#match")),
        ("self", Some("self_")),
        ("Self", Some("self_")),
        ("crate", Some("crate_")),
        ("super", Some("super_")),
        ("_", None),
        ("", None),
    ];

    for (column, expected) in cases {
        assert_eq!(field_name(column).as_deref(), expected, "{column:?}");
    }
}
