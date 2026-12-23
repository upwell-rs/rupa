//! Tests of what `#[derive(EnumValue)]` reads and refuses.

use syn::parse_str;

use super::EnumLabels;

/// The enum `source` declares.
fn declared(source: &str) -> EnumLabels {
    let input = parse_str(source).expect("a type");

    EnumLabels::parse(&input).unwrap_or_else(|e| panic!("`{source}` should parse: {e}"))
}

/// Every reason `source` is refused.
fn refusals(source: &str) -> Vec<String> {
    let input = parse_str(source).expect("a type");

    match EnumLabels::parse(&input) {
        Ok(_) => panic!("`{source}` should be refused"),
        Err(e) => e.into_iter().map(|e| e.to_string()).collect(),
    }
}

#[test]
fn a_type_name_is_quoted_with_its_schema() {
    let cases = [
        (r#"name = "status""#, r#""status""#),
        (
            r#"schema = "sales", name = "status""#,
            r#""sales"."status""#,
        ),
        (r#"name = "Order Status""#, r#""Order Status""#),
        (r#"name = "a\"b", schema = "c.d""#, r#""c.d"."a""b""#),
    ];

    for (options, quoted) in cases {
        let declared = declared(&format!("#[enum_value({options})] enum E {{ A }}"));

        assert_eq!(declared.name.expect("a name").quoted(), quoted);
    }

    assert!(declared("enum E { A }").name.is_none());
}

#[test]
fn a_misuse_says_what_is_expected() {
    let cases = [
        ("struct S;", "`EnumValue` is for enums"),
        ("enum E {}", "needs a variant"),
        ("enum E<const N: usize> { A }", "no generic parameters"),
        (
            r#"#[enum_value(table = "t")] enum E { A }"#,
            "expected `schema`, `name` or `rename_all`",
        ),
        (
            r#"enum E { #[enum_value(name = "a")] A }"#,
            "expected `rename`",
        ),
        (
            r#"#[enum_value(schema = "sales")] enum E { A }"#,
            "give its `name` too",
        ),
        (
            r#"#[enum_value(name = "")] enum E { A }"#,
            "a name cannot be empty",
        ),
        (
            r#"#[enum_value(schema = "", name = "e")] enum E { A }"#,
            "a name cannot be empty",
        ),
        (
            r#"#[enum_value(name = "a")] #[enum_value(name = "b")] enum E { A }"#,
            "given twice",
        ),
        (
            r#"enum E { #[enum_value(rename = "a", rename = "b")] A }"#,
            "given twice",
        ),
    ];

    for (source, expected) in cases {
        let refusals = refusals(source);

        assert_eq!(refusals.len(), 1, "{source}");
        assert!(refusals[0].contains(expected), "{source}: {}", refusals[0]);
    }
}

#[test]
fn each_duplicate_label_is_refused() {
    let refusals = refusals(
        r#"#[enum_value(rename_all = "lowercase")]
        enum E { A, #[enum_value(rename = "a")] B, #[enum_value(rename = "a")] C }"#,
    );

    assert_eq!(refusals.len(), 2);
    assert!(refusals[0].starts_with("`A` and `B` have the same label `a`"));
    assert!(refusals[1].starts_with("`B` and `C` have the same label `a`"));
}
