//! Error kinds: every backend classifies a failure alike, on its own error
//! and through `rupa::DatabaseError`.

use rupa::ErrorKind;

use super::*;
use crate::fixture::Label;

/// The kind of `r`'s error. The driver's error and the `rupa::DatabaseError` it
/// becomes must agree.
fn kind_of<T: Debug, E: ExecError>(r: Result<T, E>) -> ErrorKind {
    let e = match r {
        Ok(v) => panic!("expected an error, got Ok({v:?})"),
        Err(e) => e,
    };
    let kind = e.kind();
    let erased = e.into_error();

    assert_eq!(erased.kind(), kind, "the kind survives erasure: {erased}");

    kind
}

fn label(id: i64, item_id: i64) -> Label {
    Label {
        id,
        item_id,
        name: format!("label {id}"),
    }
}

/// `NotFound` and `TooManyRows` are kinds too, and `rupa::DatabaseError` answers
/// `is_not_found` / `is_too_many_rows` for them.
pub async fn case_row_count_errors_have_their_kinds<E: AsyncExecutor>(e: &E) {
    seed(e).await;

    let none = select::<Item>()
        .filter(Item::ID.eq(99))
        .one()
        .execute(e)
        .await
        .map_err(ExecError::into_error);
    let several = select::<Item>()
        .optional()
        .execute(e)
        .await
        .map_err(ExecError::into_error);

    let none = none.expect_err("no row matches");
    assert_eq!(none.kind(), ErrorKind::NotFound);
    assert!(none.is_not_found());
    assert!(!none.is_too_many_rows());

    let several = several.expect_err("every row matches");
    assert_eq!(several.kind(), ErrorKind::TooManyRows);
    assert!(several.is_too_many_rows());
    assert!(!several.is_not_found());
}

/// A duplicate primary key, a duplicate declared unique key and an update
/// onto a taken key are all `UniqueViolation`.
pub async fn case_a_duplicate_key_is_a_unique_violation<E: AsyncExecutor>(e: &E) {
    seed(e).await;
    insert::<Setting>()
        .value(&NewSetting::new("dev", "a", "1"))
        .affected()
        .execute(e)
        .await
        .expect("a first setting");

    let primary_key = insert::<Item>()
        .value(&items()[0])
        .affected()
        .execute(e)
        .await;
    let unique_key = insert::<Setting>()
        .value(&NewSetting::new("dev", "a", "2"))
        .affected()
        .execute(e)
        .await;
    let updated_onto = update::<Item>()
        .set(Item::ID, &1)
        .filter(Item::ID.eq(2))
        .affected()
        .execute(e)
        .await;

    assert_eq!(kind_of(primary_key), ErrorKind::UniqueViolation);
    assert_eq!(kind_of(unique_key), ErrorKind::UniqueViolation);
    assert_eq!(kind_of(updated_onto), ErrorKind::UniqueViolation);
}

/// A row referencing a missing row, deleting a referenced row and pointing
/// a reference at a missing row are all `ForeignKeyViolation`, and change
/// nothing.
pub async fn case_a_missing_reference_is_a_foreign_key_violation<E: AsyncExecutor>(e: &E) {
    seed(e).await;
    insert::<Label>()
        .value(&label(1, 1))
        .affected()
        .execute(e)
        .await
        .expect("a label of an existing item");

    let orphan = insert::<Label>()
        .value(&label(2, 99))
        .affected()
        .execute(e)
        .await;
    let referenced = delete::<Item>()
        .filter(Item::ID.eq(1))
        .affected()
        .execute(e)
        .await;
    let repointed = update::<Label>()
        .set(Label::ITEM_ID, &99)
        .filter(Label::ID.eq(1))
        .affected()
        .execute(e)
        .await;

    assert_eq!(kind_of(orphan), ErrorKind::ForeignKeyViolation);
    assert_eq!(kind_of(referenced), ErrorKind::ForeignKeyViolation);
    assert_eq!(kind_of(repointed), ErrorKind::ForeignKeyViolation);

    let labels = select::<Label>().all().execute(e).await.expect("labels");
    assert_eq!(labels, [label(1, 1)], "no failed write took effect");
    assert_eq!(ids(e, Item::ID.eq(1)).await, [1], "the item stays");
}
