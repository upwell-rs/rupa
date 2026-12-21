//! Tests of [`Json`] as a column value.

use std::collections::{BTreeMap, HashMap};

use serde::Deserialize;

use super::*;
use crate::schema::ColumnType;

/// A document.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Prefs {
    theme: String,
    beta: bool,
}

impl Prefs {
    fn is_dark(&self) -> bool {
        self.theme == "dark"
    }
}

fn dark() -> Prefs {
    Prefs {
        theme: "dark".into(),
        beta: true,
    }
}

#[test]
fn the_column_is_a_json_column() {
    assert_eq!(<Json<Prefs> as ScalarColumn>::KIND, StorageKind::Json);
    assert_eq!(
        <Option<Json<Prefs>> as ScalarColumn>::KIND,
        StorageKind::Json
    );
    assert_eq!(<Option<String> as ScalarColumn>::KIND, StorageKind::Scalar);
    assert_eq!(<Json<Prefs> as ScalarColumn>::SQL_TYPE, SqlType::Json);
    assert_eq!(<Json<Prefs> as ScalarColumn>::COLUMN_TYPE, ColumnType::Json);
    const { assert!(!<Json<Prefs> as ScalarColumn>::NULLABLE) };
    const { assert!(<Option<Json<Prefs>> as ScalarColumn>::NULLABLE) };
}

#[test]
fn documents_round_trip_through_values() {
    let value = Json(dark()).to_value();

    assert_eq!(
        value,
        Value::Json(serde_json::json!({"theme": "dark", "beta": true}))
    );
    assert_eq!(
        Json::<Prefs>::from_value(value).expect("decodes"),
        Json(dark())
    );
}

#[test]
fn none_is_sql_null_and_an_inner_none_is_json_null() {
    assert_eq!(
        Option::<Json<Prefs>>::None.to_value(),
        Value::Null(SqlType::Json)
    );
    assert_eq!(
        Json(Option::<Prefs>::None).to_value(),
        Value::Json(serde_json::Value::Null)
    );
    assert_eq!(
        Option::<Json<Prefs>>::from_value(Value::Null(SqlType::Json)).expect("decodes"),
        None
    );
}

#[test]
fn mismatched_values_fail_to_decode() {
    let wrong_shape = Json::<Prefs>::from_value(Value::Json(serde_json::json!([1, 2])));
    let wrong_type = Json::<Prefs>::from_value(Value::Text("{}".into()));

    assert!(wrong_shape.is_err());
    assert!(wrong_type.is_err());
}

#[test]
fn serde_sees_through_the_wrapper() {
    let text = serde_json::to_string(&Json(dark())).expect("serializes");
    let back: Json<Prefs> = serde_json::from_str(&text).expect("deserializes");

    assert_eq!(text, r#"{"theme":"dark","beta":true}"#);
    assert_eq!(back, Json(dark()));
}

#[test]
fn the_document_is_used_through_the_wrapper() {
    fn theme(prefs: &Prefs) -> &str {
        &prefs.theme
    }

    let mut document = Json(dark());

    assert!(document.is_dark());

    document.theme = "light".into();

    assert!(!document.is_dark());
    assert_eq!(theme(&document), "light");
}

#[test]
fn the_document_is_lent_to_generic_functions() {
    fn is_dark(prefs: impl AsRef<Prefs>) -> bool {
        prefs.as_ref().is_dark()
    }

    fn lighten(mut prefs: impl AsMut<Prefs>) {
        prefs.as_mut().theme = "light".into();
    }

    fn darken(prefs: &mut impl BorrowMut<Prefs>) {
        prefs.borrow_mut().theme = "dark".into();
    }

    let mut document = Json(dark());

    assert!(is_dark(&document));

    lighten(&mut document);

    assert!(!is_dark(&document));

    darken(&mut document);

    assert!(is_dark(&document));
}

#[test]
fn as_ref_stays_unambiguous_around_and_inside_the_wrapper() {
    let nullable = Some(Json(dark()));
    let bytes = Json(vec![1_u8, 2]);

    assert_eq!(nullable.as_ref().map(|prefs| prefs.is_dark()), Some(true));
    assert_eq!(bytes.as_ref(), &[1, 2]);
}

#[test]
fn a_map_keyed_by_documents_is_searched_with_a_plain_one() {
    let hashed = HashMap::from([(Json(vec!["a", "b"]), 1), (Json(vec!["c"]), 2)]);
    let ordered = BTreeMap::from([(Json(vec!["a", "b"]), 1), (Json(vec!["c"]), 2)]);

    assert_eq!(hashed.get(&vec!["a", "b"]), Some(&1));
    assert_eq!(hashed.get(&vec!["b", "a"]), None);
    assert_eq!(ordered.get(&vec!["c"]), Some(&2));
}

#[test]
fn a_document_compares_with_a_plain_one() {
    assert_eq!(Json(dark()), dark());
    assert_ne!(Json(3), 4);
    assert!(Json(3) < 4);
    assert!(Json(f64::NAN).partial_cmp(&1.0).is_none());
}

#[test]
fn a_document_prints_as_the_plain_one_does() {
    let ratio = Json(1.25_f64);

    assert_eq!(ratio.to_string(), "1.25");
    assert_eq!(format!("{ratio:>6.1}"), format!("{:>6.1}", 1.25_f64));
}

#[test]
fn a_document_iterates_collects_and_extends_as_the_plain_one_does() {
    let mut scores: Json<Vec<i64>> = (1..=2).collect();

    scores.extend([3]);

    for score in scores.iter_mut() {
        *score *= 10;
    }

    assert_eq!(scores.iter().sum::<i64>(), 60);

    let mut seen = Vec::new();

    for score in scores {
        seen.push(score);
    }

    assert_eq!(seen, [10, 20, 30]);
}

#[test]
fn a_bound_on_borrowed_iteration_still_infers_its_type() {
    fn count<T>(items: T) -> usize
    where
        for<'a> &'a T: IntoIterator,
    {
        (&items).into_iter().count()
    }

    assert_eq!(count(vec![1, 2]), 2);
}

#[test]
fn a_document_converts_from_and_to_the_plain_one() {
    let document: Json<Prefs> = dark().into();
    let prefs: Prefs = Json::into_inner(document);

    assert_eq!(prefs, dark());
}

#[test]
fn into_inner_leaves_the_name_to_the_document() {
    /// A document with a method named like the wrapper's function.
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Celsius(i32);

    impl Celsius {
        fn into_inner(self) -> i32 {
            self.0
        }
    }

    let document = Json(Celsius(21));
    let nullable = Some(document);

    assert_eq!(document.into_inner(), 21);
    assert_eq!(Json::into_inner(document), Celsius(21));
    assert_eq!(nullable.map(Json::into_inner), Some(Celsius(21)));
}
