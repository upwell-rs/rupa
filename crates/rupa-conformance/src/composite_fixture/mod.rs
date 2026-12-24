//! Tables with composite columns, PostgreSQL's only: a type with a field of
//! every column type, an enum, a domain and another composite among them, a
//! composite id, and Rust types that declare other fields than the
//! database's type has. The types are in a schema the reset keeps, since a
//! connection's prepared statements hold on to a type they bind.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use rupa::prelude::*;
use rupa::{Decimal, VarChar};

use crate::enum_fixture::Status;

/// A point: the type of a composite id, and a field of [`Contents`].
#[derive(Composite, Debug, Clone, Copy, PartialEq, Eq, Hash)]
#[composite(schema = "Composite Types", name = "point")]
pub struct Point {
    pub x: Option<i32>,
    pub y: Option<i32>,
}

impl Point {
    /// The point at `x`, `y`.
    pub const fn at(x: i32, y: i32) -> Self {
        Self {
            x: Some(x),
            y: Some(y),
        }
    }
}

/// What a parcel holds: a field of every column type.
#[derive(Composite, Debug, Clone, PartialEq, Default)]
#[composite(schema = "Composite Types", name = "parcel \"contents\"")]
pub struct Contents {
    pub fragile: Option<bool>,
    pub small: Option<i16>,
    pub count: Option<i32>,
    pub big: Option<i64>,
    pub ratio: Option<f32>,
    pub weight: Option<f64>,
    pub label: Option<String>,
    pub code: Option<VarChar<8>>,
    pub data: Option<Vec<u8>>,
    pub day: Option<NaiveDate>,
    pub at: Option<NaiveTime>,
    pub local: Option<NaiveDateTime>,
    pub stamp: Option<DateTime<Utc>>,
    pub meta: Option<Json<serde_json::Value>>,
    pub price: Option<Decimal<10, 2>>,
    pub status: Option<Status>,
    #[composite(rename = "qty")]
    pub quantity: Option<i32>,
    pub spot: Option<Point>,
}

/// A parcel: a required composite column and a nullable one.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "parcels",
    schema = "conformance",
    get,
    insert,
    update,
    update_columns
)]
pub struct Parcel {
    #[id]
    pub id: i64,
    pub origin: Point,
    pub contents: Option<Contents>,
}

/// A note per point: a composite id.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "spots",
    schema = "conformance",
    unique_keys(),
    get,
    insert,
    update,
    update_columns,
    delete
)]
pub struct Spot {
    #[id]
    pub spot: Point,
    pub note: String,
}

/// [`Point`] with a field the database's type has not.
#[derive(Composite, Debug, Clone, Copy, PartialEq)]
#[composite(schema = "Composite Types", name = "point")]
pub struct WiderPoint {
    pub x: Option<i32>,
    pub y: Option<i32>,
    pub z: Option<i32>,
}

/// [`Point`] without a field the database's type has.
#[derive(Composite, Debug, Clone, Copy, PartialEq)]
#[composite(schema = "Composite Types", name = "point")]
pub struct NarrowerPoint {
    pub x: Option<i32>,
}

/// [`Point`] with its fields swapped: of one type, so a value would land in
/// the other field unnoticed if the names were not checked.
#[derive(Composite, Debug, Clone, Copy, PartialEq)]
#[composite(schema = "Composite Types", name = "point")]
pub struct SwappedPoint {
    pub y: Option<i32>,
    pub x: Option<i32>,
}

/// A composite whose field the database has of `point_yx`, the fields of
/// [`Point`]'s type in the other order, while the Rust type declares a
/// [`Point`]: a nested value is checked against its field's type.
#[derive(Composite, Debug, Clone, Copy, PartialEq)]
#[composite(schema = "Composite Types", name = "pin")]
pub struct Pin {
    pub at: Option<Point>,
}

/// A pin per id.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "pins", schema = "conformance", get, insert)]
pub struct Pinned {
    #[id]
    pub id: i64,
    pub pin: Option<Pin>,
}

/// A composite type of no fields.
#[derive(Composite, Debug, Clone, Copy, PartialEq)]
#[composite(schema = "Composite Types", name = "nothing")]
pub struct Nothing {}

/// A composite of no fields per id.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "voids", schema = "conformance", get, insert)]
pub struct Void {
    #[id]
    pub id: i64,
    pub nothing: Option<Nothing>,
}

/// The table of [`Parcel`], read with a point type of other fields.
macro_rules! misdeclared {
    ($($(#[$doc:meta])* $parcel:ident: $point:ty = $value:expr;)*) => {$(
        $(#[$doc])*
        #[derive(Debug, Clone, PartialEq, Entity)]
        #[entity(table = "parcels", schema = "conformance", get)]
        pub struct $parcel {
            #[id]
            pub id: i64,
            pub origin: $point,
        }

        impl $parcel {
            /// A point of the misdeclared type.
            pub const POINT: $point = $value;
        }
    )*};
}

misdeclared! {
    /// Parcels read with [`WiderPoint`].
    WiderParcel: WiderPoint = WiderPoint { x: Some(1), y: Some(2), z: Some(3) };
    /// Parcels read with [`NarrowerPoint`].
    NarrowerParcel: NarrowerPoint = NarrowerPoint { x: Some(1) };
    /// Parcels read with [`SwappedPoint`].
    SwappedParcel: SwappedPoint = SwappedPoint { y: Some(2), x: Some(1) };
}

/// Contents with every field set.
pub fn full() -> Contents {
    let day = NaiveDate::from_ymd_opt(2026, 12, 21).expect("a date");
    let at = NaiveTime::from_hms_micro_opt(13, 45, 30, 250_000).expect("a time");

    Contents {
        fragile: Some(true),
        small: Some(-7),
        count: Some(70_000),
        big: Some(9_000_000_000),
        ratio: Some(0.5),
        weight: Some(12.25),
        label: Some(r#"a "quoted", (parenthesized) \ label"#.to_owned()),
        code: Some(VarChar::new("AB-12").expect("eight characters at most")),
        data: Some(vec![0, 1, 0xff, b'(', b',']),
        day: Some(day),
        at: Some(at),
        local: Some(day.and_time(at)),
        stamp: Some(day.and_time(at).and_utc()),
        meta: Some(Json(serde_json::json!({"tags": ["a", "b"], "n": 1}))),
        price: Some("1234.50".parse().expect("a price")),
        status: Some(Status::Paused),
        quantity: Some(3),
        spot: Some(Point::at(4, -5)),
    }
}

/// A parcel of full contents, one of contents whose fields are all `NULL`
/// but one, and one without contents.
pub fn parcels() -> Vec<Parcel> {
    vec![
        Parcel {
            id: 1,
            origin: Point::at(1, 2),
            contents: Some(full()),
        },
        Parcel {
            id: 2,
            origin: Point::at(3, 4),
            contents: Some(Contents {
                spot: Some(Point {
                    x: None,
                    y: Some(1),
                }),
                ..Contents::default()
            }),
        },
        Parcel {
            id: 3,
            origin: Point {
                x: Some(5),
                y: None,
            },
            contents: None,
        },
    ]
}
