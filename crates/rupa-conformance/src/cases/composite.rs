//! Composite primary keys: `get`, keyed writes and upserts take the whole
//! key as a tuple, borrowed or owned, and the key is unique only as a whole.

use rupa::VarChar;

use super::*;
use crate::fixture::Entry;

async fn seed_entries<E: AsyncExecutor>(e: &E) {
    let n = insert::<Entry>()
        .values(&[
            Entry::new("main", "a.b", "one"),
            Entry::new("main", "a.c", "two"),
            Entry::new("dev", "a.b", "three"),
        ])
        .affected()
        .execute(e)
        .await
        .expect("seed entries");

    assert_eq!(n, 3);
}

async fn entries<E: AsyncExecutor>(e: &E) -> Vec<Entry> {
    select::<Entry>()
        .order_by(Entry::STACK.asc())
        .order_by(Entry::KEY.asc())
        .all()
        .execute(e)
        .await
        .expect("select entries")
}

/// `get`, `update().one`, `delete().by_id` and `delete().one` each touch
/// exactly the row the whole key names, with a borrowed or an owned key.
pub async fn case_crud_by_a_composite_id<E: AsyncExecutor>(e: &E) {
    seed_entries(e).await;

    let owned: (VarChar<64>, VarChar<64>) = (
        VarChar::new("main").expect("fits"),
        VarChar::new("a.b").expect("fits"),
    );
    let borrowed = get::<Entry>(&("main", "a.b"))
        .execute(e)
        .await
        .expect("get by (&str, &str)");
    let by_owned = get::<Entry>(&owned)
        .execute(e)
        .await
        .expect("get by the owned id");
    let missing = get::<Entry>(&("main", "a.d"))
        .execute(e)
        .await
        .expect("get");

    assert_eq!(borrowed.as_ref().map(|r| r.value.as_str()), Some("one"));
    assert_eq!(by_owned, borrowed);
    assert_eq!(missing, None, "one matching part is not the key");

    let changed = Entry {
        value: "uno".into(),
        hits: 7,
        ..Entry::new("main", "a.b", "")
    };
    let updated = update::<Entry>()
        .one(&changed)
        .affected()
        .execute(e)
        .await
        .expect("update by entity");
    let by_id = delete::<Entry>()
        .by_id(&("dev", "a.b"))
        .affected()
        .execute(e)
        .await
        .expect("delete by id");
    let one = delete::<Entry>()
        .one(&Entry::new("main", "a.c", ""))
        .build::<bool>()
        .execute(e)
        .await
        .expect("delete one");

    assert_eq!((updated, by_id), (1, 1));
    assert!(one);
    assert_eq!(entries(e).await, [changed], "the other rows are gone");
}

/// A duplicate of the whole key is an error; sharing one part is not.
pub async fn case_a_composite_key_is_unique_as_a_whole<E: AsyncExecutor>(e: &E) {
    seed_entries(e).await;

    let duplicate = insert::<Entry>()
        .value(&Entry::new("dev", "a.b", "again"))
        .affected()
        .execute(e)
        .await;
    let shared_parts = insert::<Entry>()
        .value(&Entry::new("dev", "a.c", "four"))
        .affected()
        .execute(e)
        .await
        .expect("each part is taken, the key is not");

    assert!(duplicate.is_err(), "the whole key is taken");
    assert_eq!(shared_parts, 1);
    assert_eq!(entries(e).await.len(), 4);
}

/// An upsert whose conflict target is the composite primary key updates the
/// row with that key in place.
pub async fn case_upsert_on_a_composite_key<E: AsyncExecutor>(e: &E) {
    seed_entries(e).await;

    let put = |entry: Entry| async move {
        insert::<Entry>()
            .value(&entry)
            .on_conflict((Entry::STACK, Entry::KEY))
            .do_update((Entry::VALUE, Entry::HITS))
            .affected()
            .execute(e)
            .await
            .expect("upsert on the composite key")
    };

    put(Entry {
        hits: 9,
        ..Entry::new("main", "a.b", "updated")
    })
    .await;
    put(Entry::new("ops", "a.b", "new")).await;

    let found = get::<Entry>(&("main", "a.b"))
        .execute(e)
        .await
        .expect("get");

    assert_eq!(
        found.map(|r| (r.value, r.hits)),
        Some(("updated".into(), 9))
    );
    assert_eq!(
        entries(e).await.len(),
        4,
        "the conflicting row is updated, the new key inserted"
    );
}
