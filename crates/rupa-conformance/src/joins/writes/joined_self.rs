//! A table that joins itself, and joined rows beside loaded ones.

use super::*;

/// A category's row, with the columns that refer within the table.
pub(super) fn row(
    id: i64,
    name: &str,
    parent_id: Option<i64>,
    pinned_id: Option<i64>,
) -> CartCategory {
    CartCategory {
        id,
        name: name.into(),
        parent_id,
        pinned_id,
    }
}

pub(super) async fn categories<E: Executor>(e: &E) -> Vec<CartCategory> {
    select::<CartCategory>()
        .order_by(CartCategory::ID.asc())
        .all()
        .execute(e)
        .await
        .expect("categories")
}

/// A row joined from its own table is written as any other, and one that is
/// the model's own row is written after it.
pub async fn case_write_joins_its_own_table<E: Transactional>(e: &E) {
    let new = CategoryEdit {
        id: None,
        name: "bolts".into(),
        parent: Some(category(None, "hardware")),
    };
    let id = insert::<CartCategory>()
        .value(&new)
        .execute(e)
        .await
        .expect("inserts the category");

    assert_eq!(id, 2);
    assert_eq!(
        categories(e).await,
        [
            row(1, "hardware", None, None),
            row(2, "bolts", Some(1), None)
        ]
    );

    let changed = CategoryEdit {
        id: Some(id),
        name: "screws".into(),
        parent: Some(category(1, "tools")),
    };

    save(e, &changed).await;

    assert_eq!(
        categories(e).await,
        [row(1, "tools", None, None), row(2, "screws", Some(1), None)]
    );

    update::<CartCategory>()
        .set(CartCategory::PARENT_ID, &Some(2))
        .filter(CartCategory::ID.eq(2))
        .affected()
        .execute(e)
        .await
        .expect("refers to itself");

    let own = CategoryEdit {
        id: Some(id),
        name: "own".into(),
        parent: Some(category(id, "joined")),
    };

    save(e, &own).await;

    assert_eq!(categories(e).await[1], row(2, "joined", Some(2), None));
}

/// Joined and loaded rows are written by one save, and `delete` on the list
/// keeps the row a joined field holds, listed or not.
pub async fn case_write_joined_beside_a_list<E: Transactional>(e: &E) {
    let new = Branch {
        id: None,
        name: "bolts".into(),
        pinned_id: None,
        parent: Some(category(None, "hardware")),
        pinned: None,
        children: vec![
            category(None, "short"),
            category(None, "wide"),
            category(None, "long"),
        ],
    };
    let id = insert::<CartCategory>()
        .value(&new)
        .execute(e)
        .await
        .expect("inserts the branch");

    assert_eq!(id, 2);
    assert_eq!(
        categories(e).await,
        [
            row(1, "hardware", None, None),
            row(2, "bolts", Some(1), None),
            row(3, "short", Some(2), None),
            row(4, "wide", Some(2), None),
            row(5, "long", Some(2), None),
        ]
    );

    let pinning = Branch {
        id: Some(id),
        name: "screws".into(),
        pinned_id: Some(3),
        parent: Some(category(1, "tools")),
        pinned: Some(category(3, "pinned")),
        children: vec![category(5, "longer"), category(None, "thin")],
    };

    save(e, &pinning).await;

    assert_eq!(
        categories(e).await,
        [
            row(1, "tools", None, None),
            row(2, "screws", Some(1), Some(3)),
            row(3, "pinned", Some(2), None),
            row(5, "longer", Some(2), None),
            row(6, "thin", Some(2), None),
        ]
    );

    let emptied = Branch {
        children: Vec::new(),
        ..pinning
    };

    save(e, &emptied).await;

    assert_eq!(
        categories(e).await,
        [
            row(1, "tools", None, None),
            row(2, "screws", Some(1), Some(3)),
            row(3, "pinned", Some(2), None),
        ]
    );
}
