//! The rows the cases start from.

use chrono::{DateTime, Utc};
use rupa::{VarBinary, VarChar};

use super::{Item, Meta, Nested, Price, Review, Token};

fn at(secs: i64) -> DateTime<Utc> {
    DateTime::from_timestamp(secs, 0).expect("valid timestamp")
}

/// The seed rows every `Item` case starts from.
pub fn items() -> Vec<Item> {
    let meta = |score, flag, tags: &[&str], nested: Option<&str>| Meta {
        score,
        flag,
        tags: tags.iter().map(|t| t.to_string()).collect(),
        nested: nested.map(|k| Nested { k: k.into() }),
        note: None,
    };
    vec![
        Item {
            id: 1,
            name: "apple".into(),
            label: Some("red".into()),
            qty: 3,
            active: true,
            created_at: at(1_700_000_000),
            meta: meta(5, true, &["a", "b"], None),
            extra: None,
        },
        Item {
            id: 2,
            name: "banana".into(),
            label: None,
            qty: 12,
            active: false,
            created_at: at(1_700_000_100),
            meta: meta(7, false, &[], Some("v")),
            extra: Some(meta(1, true, &["x"], None)),
        },
        Item {
            id: 3,
            name: "cherry".into(),
            label: Some("dark_red".into()),
            qty: 7,
            active: true,
            created_at: at(1_700_000_200),
            meta: meta(9, true, &["c"], Some("w")),
            extra: None,
        },
        Item {
            id: 4,
            name: "date".into(),
            label: None,
            qty: 0,
            active: true,
            created_at: at(1_700_000_300),
            meta: meta(-1, false, &[], None),
            extra: None,
        },
    ]
}

/// The seed rows of the join cases: items 1 and 3 have reviews, 2 and 4 none.
pub fn reviews() -> Vec<Review> {
    let review = |id, item_id, stars, comment: Option<&str>| Review {
        id,
        item_id,
        stars,
        comment: comment.map(Into::into),
    };
    vec![
        review(10, 1, 5, Some("great")),
        review(11, 1, 2, None),
        review(12, 3, 4, Some("ok")),
    ]
}

/// The seed rows of the bounded value cases: multi-byte text, trailing and
/// embedded zero bytes, values at their limit and a missing salt.
pub fn tokens() -> Vec<Token> {
    let bytes = |b: &[u8]| VarBinary::new(b).expect("within the limit");

    vec![
        Token {
            id: 1,
            slug: VarChar::new("héllo-wörld").expect("within the limit"),
            digest: [0xde, 0xad, 0, 0],
            secret: bytes(&[0, 1, 2, 3, 4, 5, 6, 0]),
            salt: None,
        },
        Token {
            id: 2,
            slug: VarChar::new("sixteen-chars-ok").expect("within the limit"),
            digest: [1, 2, 3, 4],
            secret: bytes(&[9]),
            salt: Some(bytes(&[7, 0])),
        },
    ]
}

/// The seed rows of the decimal cases: negatives, zero and each column's
/// boundaries, written at fewer digits than the scale where they can be.
pub fn prices() -> Vec<Price> {
    let price = |id, amount: &str, wide: &str, ratio: Option<&str>| Price {
        id,
        amount: amount.parse().expect("fits NUMERIC(6,2)"),
        wide: wide.parse().expect("fits NUMERIC(18,4)"),
        ratio: ratio.map(|r| r.parse().expect("fits NUMERIC(5,5)")),
    };
    vec![
        price(1, "1.5", "99999999999999.9999", Some("0.12345")),
        price(2, "-9999.99", "-99999999999999.9999", None),
        price(3, "9999.99", "0", Some("-0.99999")),
        price(4, "0.01", "1.0001", Some("0")),
        price(5, "-0.01", "-1", Some("0.99999")),
    ]
}
