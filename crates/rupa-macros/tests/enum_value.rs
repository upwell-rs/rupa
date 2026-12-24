//! `#[derive(EnumValue)]`: labels, casings, decoding and the column it makes.

use std::error::Error as _;

use rupa::core::custom::{CustomKind, CustomType, TypeName};
use rupa::core::schema::{ColumnType, Table};
use rupa::core::{DecodeReason, ScalarColumn, SqlType, StorageKind, Value, ValueRef};
use rupa::prelude::*;
use serde::{Deserialize, Serialize};

/// The status of an order, of a PostgreSQL type of its own.
#[derive(EnumValue, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[enum_value(schema = "sales", name = "order_status", rename_all = "kebab-case")]
enum OrderStatus {
    New,
    InProgress,
    #[enum_value(rename = "On \"Hold\"")]
    Paused,
}

/// An enum without a PostgreSQL type or a casing, and with a variant named
/// like a keyword.
#[derive(EnumValue, Serialize, Deserialize, Debug, Clone, PartialEq)]
#[allow(
    non_camel_case_types,
    reason = "the label of a raw identifier is tested"
)]
enum Plain {
    AsWritten,
    r#type,
}

/// [`OrderStatus`] as another application knows it.
#[derive(EnumValue)]
enum Later {
    #[enum_value(rename = "in-progress")]
    InProgress,
}

/// An enum in every place a field can have one.
#[derive(Entity, Debug, Clone, PartialEq)]
#[entity(table = "orders", get, insert, update, update_columns)]
struct Order {
    #[id]
    status: OrderStatus,
    previous: Option<OrderStatus>,
    plain: Plain,
    #[column(json)]
    document: Plain,
}

/// Declares an enum with the casing `$casing` for `EnumValue` and for serde,
/// and checks that both name every variant alike.
macro_rules! same_as_serde {
    ($($casing:literal),+ $(,)?) => {$({
        /// Variants of one word, of several and with numbers.
        #[derive(EnumValue, Serialize, Debug)]
        #[enum_value(rename_all = $casing)]
        #[serde(rename_all = $casing)]
        enum Cased {
            New,
            InProgress,
            VeryLongName,
            X,
            HTTPError,
            Level2,
            Level10Boss,
            Http2Server,
            V2,
            With_Underscore,
            #[enum_value(rename = "As It Is")]
            #[serde(rename = "As It Is")]
            Renamed,
        }

        let variants = [
            Cased::New,
            Cased::InProgress,
            Cased::VeryLongName,
            Cased::X,
            Cased::HTTPError,
            Cased::Level2,
            Cased::Level10Boss,
            Cased::Http2Server,
            Cased::V2,
            Cased::With_Underscore,
            Cased::Renamed,
        ];

        for variant in variants {
            let serde = serde_json::to_value(&variant).expect("a unit variant");

            assert_eq!(serde, variant.label(), "{variant:?} in {}", $casing);
        }
    })+};
}

#[test]
#[allow(
    non_camel_case_types,
    reason = "a variant with an underscore is tested"
)]
fn every_casing_gives_what_serde_does() {
    same_as_serde!(
        "lowercase",
        "UPPERCASE",
        "PascalCase",
        "camelCase",
        "snake_case",
        "SCREAMING_SNAKE_CASE",
        "kebab-case",
        "SCREAMING-KEBAB-CASE",
    );
}

#[test]
fn labels_are_what_the_attributes_say() {
    let statuses = [
        (OrderStatus::New, "new"),
        (OrderStatus::InProgress, "in-progress"),
        (OrderStatus::Paused, "On \"Hold\""),
    ];

    for (status, label) in statuses {
        assert_eq!(status.label(), label);
        assert_eq!(OrderStatus::from_label(label), Some(status));
    }

    assert_eq!(Plain::AsWritten.label(), "AsWritten");
    assert_eq!(Plain::r#type.label(), "type");
    assert_eq!(OrderStatus::from_label("NEW"), None);
}

#[test]
fn the_type_holds_the_name_and_the_labels() {
    let name = TypeName::new(Some("sales"), "order_status", r#""sales"."order_status""#);

    assert_eq!(OrderStatus::NAME, "OrderStatus");
    assert_eq!(OrderStatus::TYPE.name, Some(name));
    assert_eq!(
        OrderStatus::TYPE.kind,
        CustomKind::Enum {
            labels: &["new", "in-progress", "On \"Hold\""],
        }
    );
    assert_eq!(
        *Plain::TYPE,
        CustomType::enumeration(&["AsWritten", "type"])
    );
}

#[test]
fn a_value_is_bound_and_read_without_a_copy() {
    let status = OrderStatus::Paused;
    let label = status.enum_label();
    let read = OrderStatus::TYPE.read_text(label.as_str());
    let Value::Enum(read) = read else {
        panic!("expected a label, got {read:?}");
    };

    assert!(std::ptr::eq(label.as_str(), OrderStatus::TYPE.labels()[2]));
    assert!(std::ptr::eq(read.as_str(), label.as_str()));

    assert_eq!(status.to_value(), Value::Enum(label));
    assert_eq!(status.to_value_ref(), ValueRef::Enum(label));
    assert_eq!(Some(status).to_value_ref(), ValueRef::Enum(label));
    assert_eq!(
        None::<OrderStatus>.to_value(),
        Value::Null(SqlType::Custom(OrderStatus::TYPE))
    );
}

#[test]
fn a_label_or_its_text_is_decoded() {
    let decoded = [
        Value::Enum(OrderStatus::InProgress.enum_label()),
        Value::Text("in-progress".into()),
        Value::Enum(Later::InProgress.enum_label()),
    ];

    for value in decoded {
        let status = OrderStatus::from_value(value).expect("a label of the enum");

        assert_eq!(status, OrderStatus::InProgress);
    }
}

#[test]
fn an_unknown_label_is_a_typed_error() {
    let error = OrderStatus::from_value(Value::Text("shipped".into()))
        .expect_err("a label the enum lacks")
        .in_column("status");
    let DecodeReason::UnknownLabel(unknown) = error.reason() else {
        panic!("expected an unknown label, got {error}");
    };

    assert_eq!(unknown.label, "shipped");
    assert_eq!(unknown.name, "OrderStatus");
    assert_eq!(error.column(), Some("status"));
    assert_eq!(
        error.to_string(),
        "column `status`: `shipped` is not a label of `OrderStatus`"
    );
    assert!(
        error
            .source()
            .expect("the enum's own error")
            .is::<rupa::UnknownLabel>()
    );
}

#[test]
fn a_value_of_another_type_is_a_mismatch() {
    let null = OrderStatus::from_value(Value::Null(SqlType::Text)).expect_err("a NULL");
    let other = OrderStatus::from_value(Value::I32(1)).expect_err("a number");

    assert!(matches!(null.reason(), DecodeReason::Null { .. }));
    assert!(matches!(other.reason(), DecodeReason::Mismatch { .. }));
}

#[test]
fn a_field_is_a_column_of_its_type_and_a_marked_one_a_document() {
    let types: Vec<_> = Table::of::<Order>().columns.iter().map(|c| c.ty).collect();
    let kinds: Vec<_> = Order::COLUMNS.iter().map(|c| c.kind).collect();

    assert_eq!(
        types,
        [
            ColumnType::Custom(OrderStatus::TYPE),
            ColumnType::Custom(OrderStatus::TYPE),
            ColumnType::Custom(Plain::TYPE),
            ColumnType::Json,
        ]
    );
    assert_eq!(
        kinds,
        [
            StorageKind::Scalar,
            StorageKind::Scalar,
            StorageKind::Scalar,
            StorageKind::Json,
        ]
    );
    assert_eq!(
        Order::DOCUMENT.encode(&Plain::r#type),
        Value::Json("type".into())
    );
}
