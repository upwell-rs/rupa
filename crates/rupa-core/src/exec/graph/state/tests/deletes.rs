//! The children that are missing from a list, deleted.

use super::nested::{
    Field, Parcel, Parcels, ScannedLine, Scans, below, field, line, lines, parcel, parcels, scan,
    under_order,
};
use super::*;
use crate::ir::{Join, JoinKind};
use crate::model::{delete_children, listed_beside, save_children};

fn delete_parcels(field: &Field, children: &[Parcel]) -> Graph {
    under_order(|graph, order| delete_children::<Parcels, _, _>(graph, order, field, children, []))
}

fn ids(ids: &[i64]) -> Outcome {
    rows(ids.iter().map(|id| vec![Value::I64(*id)]).collect())
}

#[test]
fn children_missing_from_the_list_are_deleted_however_many_there_are() {
    for deleted in [0, 1, 3] {
        let mut graph = delete_parcels(
            &parcels(),
            &[
                parcel(Some(5), "a"),
                parcel(None, "new"),
                parcel(Some(6), "b"),
            ],
        );

        assert!(!graph.is_one_statement(DialectId::Sqlite));
        assert_eq!(
            below(
                &mut graph,
                DialectId::Sqlite,
                vec![Outcome::Affected(deleted)]
            ),
            ["DELETE parcels WHERE order_id = 7 AND NOT id IN (5, 6)"]
        );
    }
}

#[test]
fn an_empty_list_deletes_every_child_of_the_parent() {
    let mut graph = delete_parcels(&parcels(), &[]);

    assert_eq!(
        below(&mut graph, DialectId::Sqlite, vec![Outcome::Affected(2)]),
        ["DELETE parcels WHERE order_id = 7"]
    );
}

#[test]
fn a_delete_runs_first_and_only_among_what_the_field_loads() {
    let mut filtered = parcels();
    let children = [parcel(None, "new"), parcel(Some(5), "old")];

    filtered.children.filter = Some(equal("code", text("a")));

    let mut graph = under_order(|graph, order| {
        delete_children::<Parcels, _, _>(graph, order, &filtered, &children, [])?;
        save_children::<Parcels, _, _>(graph, order, &filtered, &children)
    });
    let outcomes = (0..3).map(|_| Outcome::Affected(1)).collect();

    assert_eq!(
        below(&mut graph, DialectId::Sqlite, outcomes),
        [
            "DELETE parcels WHERE order_id = 7 AND code = 'a' AND NOT id IN (5)",
            "UPDATE parcels SET code = 'old' WHERE id = 5 AND order_id = 7",
            "INSERT parcels (code, order_id) ('new', 7)",
        ]
    );
}

#[test]
fn a_key_is_compared_without_the_columns_of_the_link() {
    let mut graph = under_order(|graph, order| {
        delete_children::<Lines, _, _>(graph, order, &lines(), &[line(1), line(2)], [])
    });

    assert_eq!(
        below(&mut graph, DialectId::Sqlite, vec![Outcome::Affected(1)]),
        ["DELETE lines WHERE order_id = 7 AND NOT number IN (1, 2)"]
    );
}

/// The one line of an order, whose whole key links it.
const WHOLE_KEY: &[(&str, &str)] = &[("id", "order_id"), ("customer_id", "number")];

#[test]
fn a_child_whose_whole_key_is_its_link_is_the_only_one() {
    let delete = |children: &[ScannedLine]| {
        let mut graph = Graph::default();
        let customer = Link {
            column: "customer_id",
            value: Input::Value(Value::I64(3)),
        };
        let order = update_order(&mut graph, &["note"], &[customer]);
        let field = Field {
            link: WHOLE_KEY,
            ..lines()
        };

        delete_children::<Lines, _, _>(&mut graph, order, &field, children, []).expect("a key");

        let outcomes = children.is_empty().then_some(Outcome::Affected(1));

        below(
            &mut graph,
            DialectId::Sqlite,
            outcomes.into_iter().collect(),
        )
    };

    assert!(delete(&[line(1)]).is_empty());
    assert_eq!(
        delete(&[]),
        ["DELETE lines WHERE order_id = 7 AND number = 3"]
    );
}

#[test]
fn a_list_loaded_with_joins_deletes_only_what_was_loaded() {
    let mut joined = parcels();

    joined.children.from = FromClause::Join {
        base: Parcels::TABLE,
        joins: vec![Join {
            kind: JoinKind::Inner,
            table: Orders::TABLE,
            on: equal("id", value(1)),
        }],
    };

    let read_kept = "SELECT id FROM parcels WHERE order_id = 7 AND id IN (5)";
    let read_loaded = "SELECT id FROM parcels + 1 WHERE order_id = 7";

    assert_eq!(
        below(
            &mut delete_parcels(&joined, &[parcel(Some(5), "a")]),
            DialectId::Sqlite,
            vec![ids(&[5]), ids(&[4, 5, 6]), Outcome::Affected(2)]
        ),
        [
            read_kept,
            read_loaded,
            "DELETE parcels WHERE order_id = 7 AND id IN (4, 6)",
        ]
    );
    assert_eq!(
        below(
            &mut delete_parcels(&joined, &[parcel(Some(5), "a")]),
            DialectId::Sqlite,
            vec![ids(&[5]), ids(&[5])]
        ),
        [read_kept, read_loaded],
        "nothing is missing"
    );
    assert_eq!(
        below(
            &mut delete_parcels(&joined, &[]),
            DialectId::Sqlite,
            vec![ids(&[])]
        ),
        [read_loaded]
    );
}

#[test]
fn a_list_too_long_for_one_statement_is_read_in_parts() {
    let limit = i64::try_from(DialectId::Sqlite.max_params()).expect("a small count");
    let children: Vec<_> = (1..=limit).map(|id| parcel(Some(id), "a")).collect();
    let mut graph = delete_parcels(&parcels(), &children);
    let stored: Vec<_> = (1..limit).collect();
    let loaded: Vec<_> = (1..=2 * limit).collect();

    let ran = below(
        &mut graph,
        DialectId::Sqlite,
        vec![
            ids(&stored),
            ids(&[limit]),
            ids(&loaded),
            Outcome::Affected(1),
            Outcome::Affected(1),
        ],
    );

    assert_eq!(ran.len(), 5);
    assert_eq!(
        ran[1],
        format!("SELECT id FROM parcels WHERE order_id = 7 AND id IN ({limit})")
    );
    assert_eq!(ran[2], "SELECT id FROM parcels WHERE order_id = 7");
    assert!(ran[3].starts_with(&format!(
        "DELETE parcels WHERE order_id = 7 AND id IN ({}, ",
        limit + 1
    )));
    assert_eq!(
        ran[4],
        format!(
            "DELETE parcels WHERE order_id = 7 AND id IN ({})",
            2 * limit
        )
    );
}

#[test]
fn a_row_that_another_list_of_the_table_holds_is_kept() {
    let own = [parcel(Some(5), "a")];
    let moved = [parcel(Some(6), "b"), parcel(None, "new")];
    let other_table = [scan(Some(8), "dock")];
    let mut graph = under_order(|graph, order| {
        let beside = [
            listed_beside::<Parcels, Parcels, _, _>(&parcels(), &moved)?,
            listed_beside::<Parcels, Scans, _, _>(&field(Scans::TABLE, &[]), &other_table)?,
        ];

        delete_children::<Parcels, _, _>(graph, order, &parcels(), &own, beside)
    });

    assert_eq!(
        below(&mut graph, DialectId::Sqlite, vec![Outcome::Affected(1)]),
        ["DELETE parcels WHERE order_id = 7 AND NOT id IN (5, 6)"]
    );
}

/// The lines whose number is the order's customer: another part of the key
/// than [`lines`] takes from the order.
fn lines_by_number() -> Field {
    Field {
        link: &[("customer_id", "number")],
        ..lines()
    }
}

/// Deletes the lines of the order 7 but `own`, and those that a list linked
/// by the number holds: what runs when the order's customer is `customer`.
fn delete_beside_numbered(own: &[ScannedLine], customer: Value) -> String {
    let answer = Outcome::Affected(1);
    let mut graph = under_order(|graph, order| {
        let beside = listed_beside::<Lines, Lines, _, _>(&lines_by_number(), &[line(1)])?;

        delete_children::<Lines, _, _>(graph, order, &lines(), own, [beside])
    });
    let ran = run(
        &mut graph,
        DialectId::Sqlite,
        vec![Outcome::Affected(1), row(vec![customer]), answer],
    )
    .expect("it runs");

    super::nested::short(&ran[2])
}

#[test]
fn a_list_linked_by_another_part_of_the_key_keeps_its_rows_by_the_whole_key() {
    assert_eq!(
        delete_beside_numbered(&[line(2)], Value::I64(3)),
        "DELETE lines WHERE order_id = 7 AND NOT number = 3 AND order_id IN (0) \
         AND NOT number IN (2)"
    );
    assert_eq!(
        delete_beside_numbered(&[line(2)], Value::Null(SqlType::I64)),
        "DELETE lines WHERE order_id = 7 AND NOT number IN (2)",
        "a `NULL` links no rows"
    );
}

#[test]
fn the_keys_of_every_list_are_read_when_one_statement_can_not_name_them() {
    let limit = i64::try_from(DialectId::Sqlite.max_params()).expect("a small count");
    let own: Vec<_> = (1..limit).map(|id| parcel(Some(id), "a")).collect();
    let customers = Field {
        link: &[("customer_id", "order_id")],
        ..parcels()
    };
    let mut graph = under_order(|graph, order| {
        let beside = [
            listed_beside::<Parcels, Parcels, _, _>(&parcels(), &[parcel(Some(limit), "b")])?,
            listed_beside::<Parcels, Parcels, _, _>(&customers, &[parcel(Some(limit + 1), "b")])?,
        ];

        delete_children::<Parcels, _, _>(graph, order, &parcels(), &own, beside)
    });
    let listed: Vec<_> = (1..=limit).collect();
    let loaded: Vec<_> = (1..=limit + 2).collect();

    let ran = below(
        &mut graph,
        DialectId::Sqlite,
        vec![
            ids(&listed),
            ids(&[limit + 1]),
            ids(&loaded),
            Outcome::Affected(1),
        ],
    );

    assert_eq!(ran.len(), 4);
    assert_eq!(
        ran[3],
        format!(
            "DELETE parcels WHERE order_id = 7 AND id IN ({})",
            limit + 2
        )
    );
}
