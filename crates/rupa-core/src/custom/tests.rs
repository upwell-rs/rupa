//! Tests of custom types, their names and their labels.

use std::collections::HashSet;

use super::*;
use crate::value::{SqlType, Value};

/// A type of two labels.
static LIGHT: CustomType = CustomType::enumeration(&["red", "green"]);

/// The same type as [`LIGHT`], at another address.
static SAME: CustomType = CustomType::enumeration(&["red", "green"]);

/// A type with other labels.
static OTHER: CustomType = CustomType::enumeration(&["red", "blue"]);

/// The types that differ from [`LIGHT`] in one thing each.
fn others() -> [CustomType; 4] {
    let name = TypeName::new(None, "light", r#""light""#);

    [
        OTHER,
        CustomType::enumeration(&["red"]),
        CustomType::enumeration(&["green", "red"]),
        LIGHT.named(name),
    ]
}

#[test]
fn a_name_keeps_its_parts_and_its_quoted_form() {
    let plain = TypeName::new(None, "light", r#""light""#);
    let odd = TypeName::new(Some("a.b"), r#"c"d"#, r#""a.b"."c""d""#);

    assert_eq!((plain.schema(), plain.name()), (None, "light"));
    assert_eq!(plain.quoted(), r#""light""#);
    assert_eq!((odd.schema(), odd.name()), (Some("a.b"), r#"c"d"#));
}

/// Checks that `$quoted` is refused as the quoted form of a name.
macro_rules! refused_names {
    ($($test:ident: $schema:expr, $name:literal, $quoted:literal;)+) => {$(
        #[test]
        #[should_panic(expected = "`quoted` is not the type's schema and name")]
        fn $test() {
            let _ = TypeName::new($schema, $name, $quoted);
        }
    )+};
}

refused_names! {
    an_unquoted_name_is_refused: None, "light", "light";
    an_unclosed_name_is_refused: None, "light", r#""light"#;
    a_name_with_more_after_it_is_refused: None, "light", r#""light"; DROP"#;
    a_quote_that_is_not_doubled_is_refused: None, r#"a"b"#, r#""a"b""#;
    a_missing_schema_is_refused: Some("s"), "light", r#""light""#;
    another_schema_is_refused: Some("s"), "light", r#""t"."light""#;
    an_empty_name_is_refused: None, "", r#""""#;
}

#[test]
fn types_are_the_same_by_content() {
    assert!(LIGHT.is(&SAME));
    assert!(LIGHT.same(&SAME));
    assert!(SqlType::Custom(&LIGHT).same(SqlType::Custom(&SAME)));
    assert!(!SqlType::Custom(&LIGHT).same(SqlType::Text));
    assert!(SqlType::Text.same(SqlType::Text));

    for other in others() {
        assert_ne!(LIGHT, other);
        assert!(!LIGHT.same(&other), "{other:?}");
    }
}

#[test]
fn a_label_is_found_by_its_exact_text() {
    let green = EnumLabel::find(&LIGHT, "green").expect("a label");

    assert_eq!(green, EnumLabel::new(&LIGHT, 1));
    assert_eq!((green.as_str(), green.position()), ("green", 1));
    assert_eq!(green.ty(), &LIGHT);
    assert_eq!(EnumLabel::find(&LIGHT, "Green"), None);
}

#[test]
fn labels_are_equal_when_type_and_label_are() {
    let red = EnumLabel::new(&LIGHT, 0);
    let same = EnumLabel::new(&SAME, 0);
    let distinct: HashSet<_> = [red, same, EnumLabel::new(&LIGHT, 1)].into();

    assert_eq!(red, same);
    assert_ne!(red, EnumLabel::new(&OTHER, 0));
    assert_eq!(distinct.len(), 2);
}

#[test]
#[should_panic(expected = "the type has no label at this position")]
fn a_position_past_the_labels_is_refused() {
    let _ = EnumLabel::new(&LIGHT, 2);
}

#[test]
fn text_that_is_no_label_stays_text() {
    assert_eq!(
        LIGHT.read_text("red"),
        Value::Enum(EnumLabel::new(&LIGHT, 0))
    );
    assert_eq!(LIGHT.read_text("blue"), Value::Text("blue".into()));
}
