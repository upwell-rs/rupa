//! Tables with array columns, PostgreSQL's only: an array of every element
//! type, enums and composites among them, a smaller table the filters,
//! shapes and prepared statements run over, and a composite with array and
//! set fields.

use chrono::{DateTime, NaiveDate, NaiveDateTime, NaiveTime, Utc};
use enumset::EnumSet;
use rupa::core::__deps::bytes::Bytes;
use rupa::core::__deps::uuid::Uuid;
use rupa::prelude::*;
use rupa::{Decimal, VarChar};

use crate::composite_fixture::{Contents, Point, full};
use crate::enum_fixture::{Size, Status};
use crate::set_fixture::Permission;

/// An array of every element type.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "bags", schema = "conformance", get, insert)]
pub struct Bag {
    #[id]
    pub id: i64,
    pub flags: Vec<bool>,
    pub smalls: Vec<i16>,
    pub counts: Vec<i32>,
    pub bigs: Vec<i64>,
    pub ratios: Vec<f32>,
    pub weights: Vec<f64>,
    pub labels: Vec<String>,
    pub codes: Vec<VarChar<8>>,
    pub blobs: Vec<Vec<u8>>,
    pub chunks: Vec<Bytes>,
    pub keys: Vec<[u8; 4]>,
    pub ids: Vec<Uuid>,
    pub days: Vec<NaiveDate>,
    pub times: Vec<NaiveTime>,
    pub locals: Vec<NaiveDateTime>,
    pub stamps: Vec<DateTime<Utc>>,
    pub metas: Vec<Json<serde_json::Value>>,
    pub prices: Vec<Decimal<10, 2>>,
    pub statuses: Vec<Status>,
    pub sizes: Vec<Size>,
    pub points: Vec<Point>,
    pub contents: Vec<Contents>,
}

impl Bag {
    /// A bag of `id` whose every array is empty.
    pub fn empty(id: i64) -> Self {
        Self {
            id,
            flags: Vec::new(),
            smalls: Vec::new(),
            counts: Vec::new(),
            bigs: Vec::new(),
            ratios: Vec::new(),
            weights: Vec::new(),
            labels: Vec::new(),
            codes: Vec::new(),
            blobs: Vec::new(),
            chunks: Vec::new(),
            keys: Vec::new(),
            ids: Vec::new(),
            days: Vec::new(),
            times: Vec::new(),
            locals: Vec::new(),
            stamps: Vec::new(),
            metas: Vec::new(),
            prices: Vec::new(),
            statuses: Vec::new(),
            sizes: Vec::new(),
            points: Vec::new(),
            contents: Vec::new(),
        }
    }

    /// A bag of `id` with two elements in every array, the first of them
    /// the text, bytes and composite a literal would have to escape.
    pub fn full(id: i64) -> Self {
        let contents = full();
        let day = contents.day.expect("a full day");
        let at = contents.at.expect("a full time");

        Self {
            id,
            flags: vec![true, false],
            smalls: vec![-7, i16::MAX],
            counts: vec![70_000, -1],
            bigs: vec![9_000_000_000, 0],
            ratios: vec![0.5, -1.25],
            weights: vec![12.25, 1e300],
            labels: vec![
                r#"a "quoted", {braced} \ label"#.to_owned(),
                "NULL".to_owned(),
            ],
            codes: vec![
                VarChar::new("AB-12").expect("eight characters at most"),
                VarChar::new("").expect("eight characters at most"),
            ],
            blobs: vec![vec![0, 1, 0xff, b'{', b','], Vec::new()],
            chunks: vec![Bytes::from_static(b"\\x00"), Bytes::from_static(&[7])],
            keys: vec![[0, 1, 2, 3], [0xff; 4]],
            ids: vec![Uuid::nil(), Uuid::from_u128(0x1234_5678_9abc_def0)],
            days: vec![day, DateTime::UNIX_EPOCH.date_naive()],
            times: vec![at, NaiveTime::MIN],
            locals: vec![day.and_time(at), day.and_time(NaiveTime::MIN)],
            stamps: vec![day.and_time(at).and_utc(), DateTime::UNIX_EPOCH],
            metas: vec![
                Json(serde_json::json!({"tags": ["a", "b"], "n": 1})),
                Json(serde_json::Value::Null),
            ],
            prices: vec![
                "1234.50".parse().expect("a price"),
                "-0.01".parse().expect("a price"),
            ],
            statuses: vec![Status::Done, Status::New, Status::Done],
            sizes: vec![Size::ExtraLarge, Size::Small],
            points: vec![Point::at(1, -2), Point { x: None, y: None }],
            contents: vec![contents, Contents::default()],
        }
    }
}

/// Tags, scores, statuses and points per id: the arrays the filters, the
/// shapes and the prepared statements run over.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "tagged",
    schema = "conformance",
    get,
    insert,
    update,
    update_columns
)]
pub struct Tagged {
    #[id]
    pub id: i64,
    pub tags: Vec<String>,
    pub scores: Option<Vec<Option<i32>>>,
    pub statuses: Vec<Status>,
    pub points: Vec<Point>,
}

/// The table of [`Tagged`], read as if its scores held no `NULL`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "tagged", schema = "conformance", get)]
pub struct StrictTagged {
    #[id]
    pub id: i64,
    pub scores: Option<Vec<i32>>,
}

/// `tags` as owned strings.
pub fn tags(tags: &[&str]) -> Vec<String> {
    tags.iter().map(|tag| (*tag).to_owned()).collect()
}

/// Three tagged rows: two tags and a `NULL` score, no tags and no scores,
/// and one tag shared with the first.
pub fn tagged() -> Vec<Tagged> {
    vec![
        Tagged {
            id: 1,
            tags: tags(&["red", "round"]),
            scores: Some(vec![Some(1), None, Some(3)]),
            statuses: vec![Status::New, Status::Paused],
            points: vec![Point::at(1, 2)],
        },
        Tagged {
            id: 2,
            tags: Vec::new(),
            scores: None,
            statuses: Vec::new(),
            points: Vec::new(),
        },
        Tagged {
            id: 3,
            tags: tags(&["round"]),
            scores: Some(Vec::new()),
            statuses: vec![Status::Done],
            points: vec![Point::at(3, 4), Point::at(1, 2)],
        },
    ]
}

/// A badge: a composite whose fields are arrays of a built-in type, an enum
/// and a composite, and a set.
#[derive(Composite, Debug, Clone, PartialEq)]
#[composite(schema = "Composite Types", name = "badge")]
pub struct Badge {
    pub tags: Option<Vec<String>>,
    pub statuses: Option<Vec<Status>>,
    pub points: Option<Vec<Point>>,
    pub permissions: Option<EnumSet<Permission>>,
}

/// A badge per id.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "badges", schema = "conformance", get, insert)]
pub struct Badged {
    #[id]
    pub id: i64,
    pub badge: Badge,
}

/// Three badged rows: one with elements in every array and permissions up
/// to the sign bit, one with empty arrays and no permissions, and one of
/// `NULL` fields.
pub fn badged() -> Vec<Badged> {
    vec![
        Badged {
            id: 1,
            badge: Badge {
                tags: Some(vec![
                    "red".to_owned(),
                    r#"a "quoted", {braced} tag"#.to_owned(),
                ]),
                statuses: Some(vec![Status::Done, Status::New]),
                points: Some(vec![Point::at(1, 2), Point { x: None, y: None }]),
                permissions: Some(Permission::Read | Permission::Admin),
            },
        },
        Badged {
            id: 2,
            badge: Badge {
                tags: Some(Vec::new()),
                statuses: Some(Vec::new()),
                points: Some(Vec::new()),
                permissions: Some(EnumSet::empty()),
            },
        },
        Badged {
            id: 3,
            badge: Badge {
                tags: None,
                statuses: None,
                points: None,
                permissions: None,
            },
        },
    ]
}
