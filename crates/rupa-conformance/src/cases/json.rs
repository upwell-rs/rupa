//! JSON fields, `Json<T>` and `#[column(json)]` over the same table: both
//! store the same documents, and both take every operation a JSON column has.

use rupa::dsl::{json_contains, json_has_key};
use rupa::{Json, count, excluded};
use serde_json::json;

use super::*;
use crate::fixture::{MarkedDocument, Meta, Nested};

fn meta(score: i64, tags: &[&str]) -> Meta {
    Meta {
        score,
        flag: score > 0,
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
        nested: Some(Nested { k: "k".into() }),
        note: None,
    }
}

/// Two rows, the first without a previous document.
fn marked() -> Vec<MarkedDocument> {
    vec![
        MarkedDocument {
            id: 1,
            body: meta(3, &["a", "b"]),
            previous: None,
            note: "first".into(),
        },
        MarkedDocument {
            id: 2,
            body: meta(-1, &[]),
            previous: Some(meta(1, &["old"])),
            note: "second".into(),
        },
    ]
}

/// `row` with `Json<T>` fields.
fn wrapped_row(row: &MarkedDocument) -> Document {
    Document {
        id: row.id,
        body: Json(row.body.clone()),
        previous: row.previous.clone().map(Json),
        note: Json(Some(row.note.clone())),
    }
}

/// The ids of the rows of `$entity` that meet a condition.
macro_rules! matching {
    ($e:expr, $entity:ident, $condition:expr) => {
        select::<$entity>()
            .filter($condition)
            .order_by($entity::ID.asc())
            .all()
            .execute($e)
            .await
            .expect("documents are filtered")
            .into_iter()
            .map(|row| row.id)
            .collect::<Vec<_>>()
    };
}

/// `COUNT` of a column of `$entity`, over the whole table.
macro_rules! counted {
    ($e:expr, $entity:ident, $column:expr) => {
        select::<$entity>()
            .column(count($column))
            .execute($e)
            .await
            .expect("documents are counted")
    };
}

async fn insert_marked<E: Executor>(e: &E, rows: &[MarkedDocument]) {
    let inserted = insert::<MarkedDocument>()
        .values(rows)
        .affected()
        .execute(e)
        .await
        .expect("marked fields bind");

    assert_eq!(inserted, rows.len() as u64);
}

/// Every stored row, as marked fields and as `Json<T>` fields.
async fn stored<E: Executor>(e: &E) -> (Vec<MarkedDocument>, Vec<Document>) {
    let marked = select::<MarkedDocument>()
        .order_by(MarkedDocument::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("documents decode into marked fields");
    let wrapped = select::<Document>()
        .order_by(Document::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("documents decode into `Json<T>` fields");

    (marked, wrapped)
}

/// Rows written from either form read back into both, and `None` is SQL
/// `NULL` in each.
pub async fn case_json_fields_round_trip_as_either_form<E: Executor>(e: &E) {
    let marked = marked();
    let wrapped = marked.iter().map(wrapped_row).collect();
    let expected = (marked, wrapped);

    insert_marked(e, &expected.0).await;
    assert_eq!(stored(e).await, expected, "written from marked fields");
    assert_eq!(matching!(e, Document, Document::PREVIOUS.is_null()), [1]);

    let removed = delete::<MarkedDocument>()
        .filter(MarkedDocument::ID.gt(0))
        .affected()
        .execute(e)
        .await
        .expect("documents are deleted");

    assert_eq!(removed, 2);

    let inserted = insert::<Document>()
        .values(&expected.1)
        .affected()
        .execute(e)
        .await
        .expect("`Json<T>` fields bind");

    assert_eq!(inserted, 2);
    assert_eq!(stored(e).await, expected, "written from `Json<T>` fields");
    assert_eq!(
        matching!(e, MarkedDocument, MarkedDocument::PREVIOUS.is_null()),
        [1]
    );
}

/// Paths, keys, containment, null tests and counts answer alike for either
/// form, nullable columns included, and `count` skips `NULL`s.
pub async fn case_json_columns_take_paths_and_containment_in_either_form<E: Executor>(e: &E) {
    insert_marked(e, &marked()).await;

    macro_rules! check {
        ($entity:ident) => {
            let tag = $entity::BODY.path("tags").index(0).text().eq("a");
            let score = $entity::BODY.path("score").cast::<i64>().lt(0);
            let previous = $entity::PREVIOUS.path("score").cast::<i64>().eq(1);
            let key = json_has_key($entity::PREVIOUS, "score");

            assert_eq!(matching!(e, $entity, tag), [1]);
            assert_eq!(matching!(e, $entity, score), [2]);
            assert_eq!(matching!(e, $entity, previous), [2]);
            assert_eq!(matching!(e, $entity, key), [2]);
            assert_eq!(matching!(e, $entity, $entity::PREVIOUS.is_not_null()), [2]);

            assert_eq!(counted!(e, $entity, $entity::BODY), [2]);
            assert_eq!(counted!(e, $entity, $entity::PREVIOUS), [1]);

            if e.dialect().supports(Capability::JsonContainment) {
                let tags = json_contains($entity::BODY, json!({ "tags": ["b"] }));
                let old = json_contains($entity::PREVIOUS, json!({ "flag": true }));

                assert_eq!(matching!(e, $entity, tags), [1]);
                assert_eq!(matching!(e, $entity, old), [2]);
            }
        };
    }

    check!(Document);
    check!(MarkedDocument);
}

/// A document is set to a field's value, to another column and to a bound
/// value, `NULL` included, in either form.
pub async fn case_json_columns_are_set_in_either_form<E: Executor>(e: &E) {
    let mut expected = marked();

    insert_marked(e, &expected).await;

    macro_rules! check {
        ($entity:ident, $document:expr) => {
            let new = $document(meta(9, &["new"]));

            update::<$entity>()
                .set($entity::BODY, &new)
                .set($entity::PREVIOUS, &None)
                .filter($entity::ID.eq(2))
                .affected()
                .execute(e)
                .await
                .expect("documents are set to values");
            update::<$entity>()
                .set_expr($entity::PREVIOUS, $entity::BODY)
                .set_expr($entity::BODY, &new)
                .filter($entity::ID.eq(1))
                .affected()
                .execute(e)
                .await
                .expect("a nullable document is set from another column");
            expected[0].previous = Some(expected[0].body.clone());
            expected[0].body = meta(9, &["new"]);
            expected[1].body = meta(9, &["new"]);
            expected[1].previous = None;

            assert_eq!(stored(e).await.0, expected, stringify!($entity));

            update::<$entity>()
                .set_expr($entity::BODY, $entity::PREVIOUS)
                .filter($entity::ID.eq(1))
                .affected()
                .execute(e)
                .await
                .expect("a document is set from a nullable column");
            update::<$entity>()
                .set_expr($entity::PREVIOUS, $document(meta(4, &["bound"])))
                .filter($entity::ID.eq(2))
                .affected()
                .execute(e)
                .await
                .expect("a nullable document is set to a bound value");
            expected[0].body = meta(3, &["a", "b"]);
            expected[1].previous = Some(meta(4, &["bound"]));

            assert_eq!(stored(e).await.0, expected, stringify!($entity));
        };
    }

    check!(Document, Json);
    check!(MarkedDocument, std::convert::identity);
}

/// An upsert overwrites a document with the proposed one, by naming the
/// column and by assigning [`excluded`], `NULL` included, in either form.
pub async fn case_json_columns_are_upserted_in_either_form<E: Executor>(e: &E) {
    let mut expected = marked();

    insert_marked(e, &expected).await;

    macro_rules! check {
        ($entity:ident, $row:expr) => {
            expected[0].body = meta(5, &["named"]);
            insert::<$entity>()
                .value(&$row(&expected[0]))
                .on_conflict($entity::ID)
                .do_update($entity::BODY)
                .affected()
                .execute(e)
                .await
                .expect("a document is upserted by name");

            assert_eq!(stored(e).await.0, expected, stringify!($entity));

            for previous in [Some(meta(7, &["proposed"])), None] {
                expected[0].body = meta(6, &["assigned"]);
                expected[0].previous = previous;
                insert::<$entity>()
                    .value(&$row(&expected[0]))
                    .on_conflict($entity::ID)
                    .do_update_set([
                        $entity::BODY.to(excluded($entity::BODY)),
                        $entity::PREVIOUS.to(excluded($entity::PREVIOUS)),
                    ])
                    .affected()
                    .execute(e)
                    .await
                    .expect("documents are upserted by assignment");

                assert_eq!(stored(e).await.0, expected, stringify!($entity));
            }
        };
    }

    check!(Document, wrapped_row);
    check!(MarkedDocument, MarkedDocument::clone);
}
