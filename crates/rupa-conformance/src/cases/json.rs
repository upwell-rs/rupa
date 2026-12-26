//! JSON fields, `Json<T>` and `#[column(json)]` over the same table: both
//! store the same documents, and both take every operation a JSON column has.

use rupa::core::prepared::{Bind, Placeholder, StaticQuery};
use rupa::dsl::{json_contains, json_has_key};
use rupa::{CanInsert, Json, bind, count, excluded};
use serde_json::json;

use super::statics::run;
use super::*;
use crate::fixture::{MarkedDocument, Meta};

/// The rows of [`Document`] read as documents that are text: a scalar type,
/// in JSON columns.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "documents",
    schema = "conformance",
    unique_keys(),
    insert,
    update_columns
)]
struct TextDocument {
    #[id]
    id: i64,
    #[column(json)]
    body: String,
    #[column(json)]
    previous: Option<String>,
    #[column(json)]
    note: String,
}

/// Two rows, the first without a previous document.
fn marked() -> Vec<MarkedDocument> {
    vec![
        MarkedDocument {
            id: 1,
            body: Meta::new(3, &["a", "b"]),
            previous: None,
            note: "first".into(),
        },
        MarkedDocument {
            id: 2,
            body: Meta::new(-1, &[]),
            previous: Some(Meta::new(1, &["old"])),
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

/// Inserts every row of `rows`.
async fn insert_all<E: Executor, D: Entity + Insertable<D> + CanInsert>(e: &E, rows: &[D]) {
    let inserted = insert::<D>()
        .values(rows)
        .affected()
        .execute(e)
        .await
        .expect("documents bind");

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

    insert_all(e, &expected.0).await;
    assert_eq!(stored(e).await, expected, "written from marked fields");
    assert_eq!(matching!(e, Document, Document::PREVIOUS.is_null()), [1]);

    let removed = delete::<MarkedDocument>()
        .filter(MarkedDocument::ID.gt(0))
        .affected()
        .execute(e)
        .await
        .expect("documents are deleted");

    assert_eq!(removed, 2);

    insert_all(e, &expected.1).await;
    assert_eq!(stored(e).await, expected, "written from `Json<T>` fields");
    assert_eq!(
        matching!(e, MarkedDocument, MarkedDocument::PREVIOUS.is_null()),
        [1]
    );
}

/// Paths, keys, containment, null tests and counts answer alike for either
/// form, nullable columns included, and `count` skips `NULL`s.
pub async fn case_json_columns_take_paths_and_containment_in_either_form<E: Executor>(e: &E) {
    insert_all(e, &marked()).await;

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

    insert_all(e, &expected).await;

    macro_rules! check {
        ($entity:ident, $document:expr) => {
            let new = $document(Meta::new(9, &["new"]));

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
            expected[0].previous = Some(std::mem::replace(
                &mut expected[0].body,
                Meta::new(9, &["new"]),
            ));
            expected[1].body = Meta::new(9, &["new"]);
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
                .set_expr($entity::PREVIOUS, $document(Meta::new(4, &["bound"])))
                .filter($entity::ID.eq(2))
                .affected()
                .execute(e)
                .await
                .expect("a nullable document is set to a bound value");
            expected[0].body = Meta::new(3, &["a", "b"]);
            expected[1].previous = Some(Meta::new(4, &["bound"]));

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

    insert_all(e, &expected).await;

    macro_rules! check {
        ($entity:ident, $row:expr) => {
            expected[0].body = Meta::new(5, &["named"]);
            insert::<$entity>()
                .values($row)
                .on_conflict($entity::ID)
                .do_update($entity::BODY)
                .affected()
                .execute(e)
                .await
                .expect("a document is upserted by name");

            assert_eq!(stored(e).await.0, expected, stringify!($entity));

            for previous in [Some(Meta::new(7, &["proposed"])), None] {
                expected[0].body = Meta::new(6, &["assigned"]);
                expected[0].previous = previous;
                insert::<$entity>()
                    .values($row)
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

    check!(Document, &wrapped_row(&expected[0]));
    check!(MarkedDocument, &expected[0]);
}

/// Sets the note and the previous text of row 1.
fn set_texts() -> Query<u64> {
    update::<TextDocument>()
        .set_expr(TextDocument::NOTE, Placeholder::<&Json<String>>::new(0))
        .set_expr(
            TextDocument::PREVIOUS,
            Placeholder::<Option<Json<String>>>::new(1),
        )
        .filter(TextDocument::ID.eq(1))
        .affected()
}

static SET_TEXTS: StaticQuery<u64> = StaticQuery::new(set_texts);

/// The one text document.
async fn text_document<E: Executor>(e: &E) -> TextDocument {
    select::<TextDocument>()
        .one()
        .execute(e)
        .await
        .expect("documents of text decode")
}

/// A field of a scalar type marked `#[column(json)]` holds a document however
/// it is set: to a value, a bound expression, a placeholder, another column
/// or the proposed row. A `None` reads back as one, from JSON `null` too.
/// Two columns that swap read the row as it was, except on MySQL, which
/// assigns left to right.
pub async fn case_a_marked_text_column_stays_a_document<E: Executor>(e: &E) {
    let text = |text: &str| text.to_owned();
    let swapped = match e.dialect().id() {
        DialectId::MySql => "some",
        _ => "bound",
    };
    let mut expected = TextDocument {
        id: 1,
        body: text("body"),
        previous: None,
        note: text("note"),
    };

    insert_all(e, std::slice::from_ref(&expected)).await;

    macro_rules! check {
        ($($note:expr, $previous:expr => $stored:literal, $old:expr;)+) => {$(
            update::<TextDocument>()
                .set_expr(TextDocument::NOTE, $note)
                .set_expr(TextDocument::PREVIOUS, $previous)
                .filter(TextDocument::ID.eq(1))
                .affected()
                .execute(e)
                .await
                .expect("a document of text is set");
            expected.note = text($stored);
            expected.previous = $old.map(text);

            assert_eq!(text_document(e).await, expected);
        )+};
    }

    check! {
        text("value"), text("old") => "value", Some("old");
        bind(Json(text("bound"))), bind(Some(Json(text("some")))) => "bound", Some("some");
        TextDocument::PREVIOUS, TextDocument::NOTE => "some", Some(swapped);
        TextDocument::BODY, TextDocument::BODY => "body", Some("body");
        TextDocument::PREVIOUS, None => "body", None::<&str>;
        TextDocument::NOTE, bind(Json(text("old"))) => "body", Some("old");
        TextDocument::NOTE, bind(Some(Json(text("some")))) => "body", Some("some");
        TextDocument::NOTE, bind(None::<Json<String>>) => "body", None::<&str>;
        TextDocument::BODY, bind(Json(None::<String>)) => "body", None::<&str>;
    }

    for (note, previous) in [("slot", Some("old slot")), ("next", None)] {
        let argument = (
            Json(text(note)),
            previous.map(|previous| Json(text(previous))),
        );
        let updated = run(e, &SET_TEXTS, &[argument.0.bind(), argument.1.bind()]).await;

        assert_eq!(updated, 1);
        expected.note = text(note);
        expected.previous = previous.map(text);
        assert_eq!(text_document(e).await, expected);
    }

    for previous in [Some(text("proposed")), None] {
        expected.note.push_str(" again");
        expected.previous = previous;
        insert::<TextDocument>()
            .values(&expected)
            .on_conflict(TextDocument::ID)
            .do_update_set([
                TextDocument::NOTE.to(excluded(TextDocument::NOTE)),
                TextDocument::PREVIOUS.to(excluded(TextDocument::PREVIOUS)),
            ])
            .affected()
            .execute(e)
            .await
            .expect("a document of text is upserted");

        assert_eq!(text_document(e).await, expected);
    }
}
