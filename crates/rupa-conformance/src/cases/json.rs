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

/// The rows of `marked` with `Json<T>` fields.
fn wrapped(marked: &[MarkedDocument]) -> Vec<Document> {
    marked
        .iter()
        .map(|row| Document {
            id: row.id,
            body: Json(row.body.clone()),
            previous: row.previous.clone().map(Json),
            note: Json(Some(row.note.clone())),
        })
        .collect()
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
    let wrapped = wrapped(&marked);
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

/// Paths, keys, containment and null tests answer alike for either form,
/// nullable columns included, and `count` skips a `Json<T>` column's `NULL`s.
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

    let counted = select::<Document>()
        .column(count(Document::PREVIOUS))
        .execute(e)
        .await
        .expect("documents are counted");

    assert_eq!(counted, [1]);
}

/// A document is replaced by a value, by another column and by an upsert's
/// proposed row.
pub async fn case_json_columns_are_set_and_upserted_in_either_form<E: Executor>(e: &E) {
    let mut expected = marked();

    insert_marked(e, &expected).await;
    update::<MarkedDocument>()
        .set(MarkedDocument::BODY, &meta(9, &["new"]))
        .set(MarkedDocument::PREVIOUS, &None)
        .filter(MarkedDocument::ID.eq(2))
        .affected()
        .execute(e)
        .await
        .expect("marked fields are set");
    update::<Document>()
        .set_expr(Document::PREVIOUS, Document::BODY)
        .filter(Document::ID.eq(1))
        .affected()
        .execute(e)
        .await
        .expect("a `Json<T>` column is set from another");
    expected[0].previous = Some(expected[0].body.clone());
    expected[1].body = meta(9, &["new"]);
    expected[1].previous = None;

    assert_eq!(stored(e).await.0, expected);

    expected[0].body = meta(5, &["marked"]);
    insert::<MarkedDocument>()
        .value(&expected[0])
        .on_conflict(MarkedDocument::ID)
        .do_update(MarkedDocument::BODY)
        .affected()
        .execute(e)
        .await
        .expect("marked fields are upserted");

    assert_eq!(stored(e).await.0, expected);

    expected[0].body = meta(6, &["wrapped"]);
    insert::<Document>()
        .value(&wrapped(&expected)[0])
        .on_conflict(Document::ID)
        .do_update_set([Document::BODY.to(excluded(Document::BODY))])
        .affected()
        .execute(e)
        .await
        .expect("`Json<T>` fields are upserted");

    assert_eq!(stored(e).await.0, expected);
}
