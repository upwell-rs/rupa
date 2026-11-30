//! Error kinds: every backend classifies a failure alike, on its own error
//! and through `rupa::DatabaseError`.

use rupa::core::SqlType;
use rupa::core::ir::Statement;
use rupa::core::query::Expect;
use rupa::{ConstraintKind, DatabaseError, ErrorKind};

use super::*;
use crate::fixture::Label;

/// `r`'s error, erased. The driver's error and the `rupa::DatabaseError` it
/// becomes must agree on the kind and the details.
fn error_of<T: Debug, E: ExecError>(r: Result<T, E>) -> DatabaseError {
    let e = match r {
        Ok(v) => panic!("expected an error, got Ok({v:?})"),
        Err(e) => e,
    };
    let kind = e.kind();
    let constraint = e.constraint().map(str::to_owned);
    let table = e.table().map(str::to_owned);
    let column = e.column().map(str::to_owned);
    let erased = e.into_error();

    assert_eq!(erased.kind(), kind, "the kind survives erasure: {erased}");
    assert_eq!(erased.constraint(), constraint.as_deref(), "{erased}");
    assert_eq!(erased.table(), table.as_deref(), "{erased}");
    assert_eq!(erased.column(), column.as_deref(), "{erased}");

    erased
}

/// The kind of `r`'s error; see [`error_of`].
fn kind_of<T: Debug, E: ExecError>(r: Result<T, E>) -> ErrorKind {
    error_of(r).kind()
}

fn label(id: i64, item_id: i64) -> Label {
    Label {
        id,
        item_id,
        name: format!("label {id}"),
    }
}

/// Inserts the first label, of item 1.
async fn first_label<E: AsyncExecutor>(e: &E) {
    seed(e).await;
    insert::<Label>()
        .value(&label(1, 1))
        .affected()
        .execute(e)
        .await
        .expect("a label of an existing item");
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
    assert!(!none.is_retryable());

    let several = several.expect_err("every row matches");
    assert_eq!(several.kind(), ErrorKind::TooManyRows);
    assert!(several.is_too_many_rows());
    assert!(!several.is_not_found());
}

/// A duplicate primary key, a duplicate declared unique key and an update
/// onto a taken key are all `Constraint(Unique)`.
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

    let unique = ErrorKind::Constraint(ConstraintKind::Unique);
    assert_eq!(kind_of(primary_key), unique);
    assert_eq!(kind_of(unique_key), unique);
    assert_eq!(kind_of(updated_onto), unique);
}

/// A row referencing a missing row, deleting a referenced row and pointing
/// a reference at a missing row are all `Constraint(ForeignKey)`, and change
/// nothing.
pub async fn case_a_missing_reference_is_a_foreign_key_violation<E: AsyncExecutor>(e: &E) {
    first_label(e).await;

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

    let foreign_key = ErrorKind::Constraint(ConstraintKind::ForeignKey);
    assert_eq!(kind_of(orphan), foreign_key);
    assert_eq!(kind_of(referenced), foreign_key);
    assert_eq!(kind_of(repointed), foreign_key);

    let labels = select::<Label>().all().execute(e).await.expect("labels");
    assert_eq!(labels, [label(1, 1)], "no failed write took effect");
    assert_eq!(ids(e, Item::ID.eq(1)).await, [1], "the item stays");
}

/// Inserting and updating `NULL` into a `NOT NULL` column are
/// `Constraint(NotNull)`. PostgreSQL names the table and the column; the
/// other backends report neither.
pub async fn case_a_null_in_a_not_null_column_is_a_not_null_violation<E: AsyncExecutor>(e: &E) {
    first_label(e).await;

    let null = || ExprNode::Param(Value::Null(SqlType::Text));
    let Statement::Insert(mut inserted) = insert::<Label>()
        .value(&label(2, 1))
        .affected()
        .into_statement()
    else {
        panic!("an insert is an insert");
    };
    let Statement::Update(mut updated) = update::<Label>()
        .set(Label::NAME, &"renamed".to_owned())
        .filter(Label::ID.eq(1))
        .affected()
        .into_statement()
    else {
        panic!("an update is an update");
    };
    let at = inserted
        .columns
        .iter()
        .position(|c| *c == "name")
        .expect("the insert sets the name");

    inserted.rows[0][at] = null();
    updated.set[0].1 = null();

    let inserted = e
        .execute(&Statement::Insert(inserted), Expect::Affected)
        .await;
    let updated = e
        .execute(&Statement::Update(updated), Expect::Affected)
        .await;

    for (what, r) in [("insert", inserted), ("update", updated)] {
        let error = error_of(r);

        assert_eq!(
            error.kind(),
            ErrorKind::Constraint(ConstraintKind::NotNull),
            "{what}: {error}"
        );

        if e.dialect().id() == DialectId::Postgres {
            assert_eq!(error.table(), Some("labels"), "{what}");
            assert_eq!(error.column(), Some("name"), "{what}");
        } else {
            assert_eq!(error.column(), None, "{what}");
            assert_eq!(error.constraint(), None, "{what}");
        }
    }

    let labels = select::<Label>().all().execute(e).await.expect("labels");
    assert_eq!(labels, [label(1, 1)], "no failed write took effect");
}

/// Inserting and updating a row that a `CHECK` constraint refuses are
/// `Constraint(Check)`. PostgreSQL names the constraint and the table; the
/// other backends do not.
///
/// The memory backend evaluates no `CHECK` constraints, so the case skips
/// it.
pub async fn case_a_failed_check_is_a_check_violation<E: AsyncExecutor>(e: &E) {
    if e.dialect().id() == DialectId::Memory {
        return;
    }

    first_label(e).await;

    let empty = Label {
        name: String::new(),
        ..label(2, 1)
    };
    let inserted = insert::<Label>().value(&empty).affected().execute(e).await;
    let updated = update::<Label>()
        .set(Label::NAME, &String::new())
        .filter(Label::ID.eq(1))
        .affected()
        .execute(e)
        .await;

    for (what, r) in [("insert", inserted), ("update", updated)] {
        let error = error_of(r);

        assert_eq!(
            error.kind(),
            ErrorKind::Constraint(ConstraintKind::Check),
            "{what}: {error}"
        );

        if e.dialect().id() == DialectId::Postgres {
            assert_eq!(error.constraint(), Some("labels_name_not_empty"), "{what}");
            assert_eq!(error.table(), Some("labels"), "{what}");
        } else {
            assert_eq!(error.constraint(), None, "{what}");
        }
    }

    let labels = select::<Label>().all().execute(e).await.expect("labels");
    assert_eq!(labels, [label(1, 1)], "no failed write took effect");
}
