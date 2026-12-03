use super::*;

fn entity() -> Path {
    syn::parse_str("Book").expect("a path")
}

fn field(source: &str) -> syn::Field {
    let item: syn::ItemStruct =
        syn::parse_str(&format!("struct F {{ {source} }}")).expect("a struct");

    item.fields.into_iter().next().expect("one field")
}

fn spec(source: &str) -> Spec {
    let field = field(source);

    match parse_field(&field, &entity()) {
        Ok(parsed) => parsed.spec,
        Err(e) => panic!("`{source}` should parse: {e}"),
    }
}

fn error(source: &str) -> String {
    let field = field(source);

    match parse_field(&field, &entity()) {
        Ok(_) => panic!("`{source}` should be refused"),
        Err(e) => e.to_string(),
    }
}

#[test]
fn operators_read_their_column() {
    let cases = [
        (
            "#[filter(eq = Book::author_id)] a: Option<i64>",
            Op::Eq,
            "Book",
            "author_id",
        ),
        (
            "#[filter(lte = published)] a: Option<i64>",
            Op::Lte,
            "Book",
            "published",
        ),
        (
            "#[filter(ilike = Author::name)] a: Option<String>",
            Op::Ilike,
            "Author",
            "name",
        ),
        (
            "#[filter(is_null = retired)] a: Option<bool>",
            Op::IsNull,
            "Book",
            "retired",
        ),
    ];

    for (source, expected, expected_entity, expected_field) in cases {
        let Spec::Column {
            op,
            entity,
            field,
            match_none,
        } = spec(source)
        else {
            panic!("`{source}` is a column operator");
        };

        assert_eq!(op, expected, "{source}");
        assert_eq!(path_key(&entity), expected_entity, "{source}");
        assert_eq!(field, expected_field, "{source}");
        assert!(!match_none, "{source}");
    }
}

#[test]
fn empty_lists_are_absent_unless_they_match_none() {
    let absent = spec("#[filter(is_in = tag)] a: Option<Vec<String>>");
    let none = spec("#[filter(is_in = tag, empty = match_none)] a: Option<Vec<String>>");

    assert!(matches!(
        absent,
        Spec::Column {
            match_none: false,
            ..
        }
    ));
    assert!(matches!(
        none,
        Spec::Column {
            match_none: true,
            ..
        }
    ));
}

#[test]
fn with_and_flatten_need_no_column() {
    let with = spec("#[filter(with = by_decade)] a: Option<i32>");
    let flatten = spec("#[filter(flatten)] a: DateRange");

    assert!(matches!(with, Spec::With(_)));
    assert!(matches!(flatten, Spec::Flatten));
}

#[test]
fn malformed_fields_are_refused() {
    let cases = [
        (
            "a: Option<i64>",
            "every field of a filter names its operator",
        ),
        ("#[filter(eq = id)] a: i64", "a filter field is an `Option`"),
        (
            "#[filter(eq = id, ne = id)] a: Option<i64>",
            "a filter field has one operator",
        ),
        (
            "#[filter(between = id)] a: Option<i64>",
            "unknown `filter` operator",
        ),
        (
            "#[filter(eq = id, empty = match_none)] a: Option<i64>",
            "`empty` applies to `is_in`",
        ),
        (
            "#[filter(is_in = id, empty = never)] a: Option<Vec<i64>>",
            "expected `absent` or `match_none`",
        ),
    ];

    for (source, expected) in cases {
        let message = error(source);

        assert!(message.contains(expected), "`{source}`: {message}");
    }
}
