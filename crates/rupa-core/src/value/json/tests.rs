//! Tests of [`Json`] as a column value.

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
fn the_document_is_lent_by_as_ref_and_as_mut() {
    fn is_dark(prefs: impl AsRef<Prefs>) -> bool {
        prefs.as_ref().is_dark()
    }

    fn lighten(mut prefs: impl AsMut<Prefs>) {
        prefs.as_mut().theme = "light".into();
    }

    let mut document = Json(dark());

    assert!(is_dark(&document));

    lighten(&mut document);

    assert!(!is_dark(&document));
}

#[test]
fn as_ref_stays_unambiguous_around_and_inside_the_wrapper() {
    let nullable = Some(Json(dark()));
    let bytes = Json(vec![1_u8, 2]);

    assert_eq!(nullable.as_ref().map(|prefs| prefs.is_dark()), Some(true));
    assert_eq!(bytes.as_ref(), &[1, 2]);
}
