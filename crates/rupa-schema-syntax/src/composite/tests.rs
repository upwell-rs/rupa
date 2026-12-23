//! Tests of what `#[derive(Composite)]` reads and refuses.

use syn::parse_str;

use super::CompositeFields;

/// The quoted type name and the field names of the struct `source`
/// declares.
fn declared(source: &str) -> (String, Vec<String>) {
    let input = parse_str(source).expect("a type");
    let declared =
        CompositeFields::parse(&input).unwrap_or_else(|e| panic!("`{source}` should parse: {e}"));

    (
        declared.name.quoted(),
        declared.fields.into_iter().map(|f| f.name).collect(),
    )
}

/// Every reason `source` is refused.
fn refusals(source: &str) -> Vec<String> {
    let input = parse_str(source).expect("a type");

    match CompositeFields::parse(&input) {
        Ok(_) => panic!("`{source}` should be refused"),
        Err(e) => e.into_iter().map(|e| e.to_string()).collect(),
    }
}

#[test]
fn a_type_name_is_quoted_with_its_schema() {
    let cases = [
        (r#"name = "address""#, r#""address""#),
        (
            r#"schema = "sales", name = "address""#,
            r#""sales"."address""#,
        ),
        (r#"name = "a\"b", schema = "c.d""#, r#""c.d"."a""b""#),
    ];

    for (options, quoted) in cases {
        let (name, _) = declared(&format!(
            "#[composite({options})] struct S {{ a: Option<i32> }}"
        ));

        assert_eq!(name, quoted);
    }
}

#[test]
fn a_field_is_named_as_written_or_renamed() {
    let (_, names) = declared(
        r#"#[composite(name = "t")] struct S {
            street: Option<String>,
            #[composite(rename = "zip code")] zip: Option<String>,
            r#type: Option<i32>,
        }"#,
    );
    assert_eq!(names, ["street", "zip code", "type"]);
}

#[test]
fn a_misuse_says_what_is_expected() {
    let cases = [
        ("enum E { A }", "`Composite` is for structs"),
        (r#"#[composite(name = "t")] struct S(i32);"#, "named fields"),
        (r#"#[composite(name = "t")] struct S;"#, "named fields"),
        (
            r#"#[composite(name = "t")] struct S<T> { a: Option<T> }"#,
            "no generic parameters",
        ),
        ("struct S { a: Option<i32> }", "names its PostgreSQL type"),
        (
            r#"#[composite(table = "t")] struct S { a: Option<i32> }"#,
            "expected `schema` or `name`",
        ),
        (
            r#"#[composite(name = "")] struct S { a: Option<i32> }"#,
            "cannot be empty",
        ),
        (
            r#"#[composite(name = "t", name = "u")] struct S { a: Option<i32> }"#,
            "given twice",
        ),
        (
            r#"#[composite(name = "t")] struct S { #[composite(name = "b")] a: Option<i32> }"#,
            "expected `rename`",
        ),
        (
            r#"#[composite(name = "t")] struct S { #[composite(rename = "")] a: Option<i32> }"#,
            "cannot be empty",
        ),
    ];

    for (source, expected) in cases {
        let refusals = refusals(source);

        assert!(
            refusals.iter().any(|r| r.contains(expected)),
            "`{source}`: expected `{expected}` among {refusals:?}"
        );
    }
}

#[test]
fn every_field_two_names_share_is_refused() {
    let refusals = refusals(
        r#"#[composite(name = "t")] struct S {
            a: Option<i32>,
            #[composite(rename = "a")] b: Option<i32>,
            #[composite(rename = "a")] c: Option<i32>,
        }"#,
    );

    assert_eq!(refusals.len(), 2, "{refusals:?}");
    assert!(refusals[0].contains("`a` and `b` are both the field `a`"));
}
