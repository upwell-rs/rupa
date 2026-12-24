//! Tests of custom types, their names and their labels.

use std::collections::HashSet;

use super::*;
use crate::error::{DecodeError, DecodeReason};
use crate::schema::ColumnType;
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

/// The name of the composite types below.
const POINT_NAME: TypeName = TypeName::new(None, "point", r#""point""#);

/// A composite of two integer fields.
static POINT: CustomType = CustomType::composite(
    POINT_NAME,
    &[
        CompositeField::new("x", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
        CompositeField::new("y", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
    ],
);

/// [`POINT`] with its fields swapped.
static SWAPPED: CustomType = CustomType::composite(
    POINT_NAME,
    &[
        CompositeField::new("y", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
        CompositeField::new("x", SqlType::I32, ColumnType::from_sql(SqlType::I32)),
    ],
);

/// A composite is told apart by its name, its fields and their order.
#[test]
fn composites_differ_by_their_fields() {
    let types: HashSet<CustomType> = [POINT, SWAPPED, LIGHT.named(POINT_NAME)].into();

    assert_eq!(types.len(), 3);
    assert!(POINT.is_composite());
    assert_eq!(POINT.fields().len(), 2);
    assert!(POINT.labels().is_empty());
    assert!(LIGHT.fields().is_empty());
}

/// The database's fields pass when they are the declared ones in their
/// order, and are named in the error otherwise.
#[test]
fn fields_are_checked_by_name_and_order() {
    let cases: [&[&str]; 3] = [&["y", "x"], &["x"], &["x", "y", "z"]];

    assert_eq!(FieldMismatch::check(&POINT, ["x", "y"]), Ok(()));

    for database in cases {
        let mismatch = FieldMismatch::check(&POINT, database.iter().copied())
            .expect_err("other fields are refused");

        assert_eq!(mismatch.database, database);
        assert_eq!(mismatch.declared, ["x", "y"]);
    }

    assert_eq!(
        FieldMismatch::check(&POINT, ["y", "x"])
            .expect_err("swapped fields are refused")
            .to_string(),
        r#"the composite type "point" has the fields (y, x) in the database, but its Rust type declares (x, y)"#
    );
}

/// Values of one type compare by their fields; a value of another type,
/// even with the same fields, is another value.
#[test]
fn composite_values_compare_by_type_and_fields() {
    let value = |ty, x| CompositeValue::new(ty, vec![Value::I32(x), Value::Null(SqlType::I32)]);

    assert_eq!(value(&POINT, 1), value(&POINT, 1));
    assert_ne!(value(&POINT, 1), value(&POINT, 2));
    assert_ne!(value(&POINT, 1), value(&SWAPPED, 1));
    assert_eq!(
        Value::Composite(value(&POINT, 1)).sql_type(),
        SqlType::Custom(&POINT)
    );
}

#[test]
#[should_panic(expected = "one value per field")]
fn a_composite_value_has_a_value_per_field() {
    let _ = CompositeValue::new(&POINT, vec![Value::I32(1)]);
}

/// Fields are decoded in order, and running out of them is an error.
#[test]
fn fields_are_decoded_in_order() {
    let mut fields =
        CompositeValue::new(&POINT, vec![Value::I32(1), Value::Null(SqlType::I32)]).into_fields();
    let x: Option<i32> = fields.next_field().expect("x decodes");
    let y: Option<i32> = fields.next_field().expect("y decodes");

    let past = fields.next_field::<Option<i32>>();

    assert_eq!((x, y), (Some(1), None));
    assert!(
        matches!(
            past.as_ref().map_err(DecodeError::reason),
            Err(DecodeReason::MissingField { ty }) if ty.composite_name() == POINT_NAME
        ),
        "{past:?}"
    );
}

/// A composite's name is its PostgreSQL type's.
#[test]
fn a_composite_always_has_a_name() {
    assert_eq!(POINT.composite_name(), POINT_NAME);
}

#[test]
#[should_panic(expected = "only a composite type")]
fn an_enum_has_no_composite_name() {
    let _ = LIGHT.named(POINT_NAME).composite_name();
}

/// An enum of [`LIGHT`]'s labels, by hand.
struct Light;

impl EnumValue for Light {
    const NAME: &'static str = "Light";
    const TYPE: &'static CustomType = &LIGHT;

    fn enum_label(&self) -> EnumLabel {
        EnumLabel::new(Self::TYPE, 0)
    }

    fn from_enum_label(_: EnumLabel) -> Option<Self> {
        Some(Self)
    }
}

#[test]
fn an_enum_has_the_labels_of_a_column_in_any_order_or_in_its_own() {
    const {
        assert!(has_labels::<Light>(&["green", "red"]));
        assert!(has_labels_in_order::<Light>(&["red", "green"]));
    }

    assert!(!has_labels_in_order::<Light>(&["green", "red"]));

    for others in [
        &["red"][..],
        &["red", "blue"],
        &["red", "green", "blue"],
        &[],
    ] {
        assert!(!has_labels::<Light>(others), "{others:?}");
        assert!(!has_labels_in_order::<Light>(others), "{others:?}");
    }
}
