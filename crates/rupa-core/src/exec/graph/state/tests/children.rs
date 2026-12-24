//! Children of a row: inserted, updated, or updated and else inserted.

use super::nested::{
    Parcel, Parcels, ScannedLine, below, line, lines, parcel, parcels, scan, short, under_order,
};
use super::*;
use crate::model::{insert_children, insert_new_children, save_children, update_children};

fn wrote(rows: u64) -> Outcome {
    Outcome::Affected(rows)
}

fn key(id: i64) -> Outcome {
    row(vec![Value::I64(id)])
}

/// A graph that inserts an order and `parcels` below it.
fn new_order(children: &[Parcel]) -> Graph {
    let mut graph = Graph::default();
    let order = graph.insert::<Orders>([("note", ValueRef::Text("gift"))], &[]);

    insert_children::<Parcels, _, _>(&mut graph, order, &parcels(), children).expect("children");

    graph
}

/// The write error `add` refuses children with.
fn refused_children(
    add: impl FnOnce(&mut Graph, NodeId) -> Result<(), ResultError>,
) -> Option<WriteError> {
    let mut graph = Graph::default();
    let order = update_order(&mut graph, &["note"], &[]);

    match add(&mut graph, order) {
        Err(ResultError::Write(error)) => Some(error),
        _ => None,
    }
}

#[test]
fn every_child_of_a_new_row_is_inserted_in_one_statement() {
    let mut graph = new_order(&[parcel(None, "a"), parcel(Some(5), "b")]);

    let ran = run(&mut graph, DialectId::Sqlite, vec![key(7), wrote(2)]).expect("it runs");

    assert_eq!(
        ran.iter().map(short).collect::<Vec<_>>(),
        [
            "INSERT orders (note) ('gift') RETURNING id",
            "INSERT parcels (code, order_id) ('a', 7), ('b', 7)",
        ]
    );
}

#[test]
fn a_row_without_children_stays_one_statement_that_reads_nothing_back() {
    let mut graph = new_order(&[]);

    assert!(graph.is_one_statement(DialectId::MySql));

    let ran = run(&mut graph, DialectId::Sqlite, vec![wrote(1)]).expect("it runs");

    assert_eq!(short(&ran[0]), "INSERT orders (note) ('gift')");
}

#[test]
fn a_child_with_children_is_inserted_alone_and_before_them() {
    let children = [
        parcel(None, "a"),
        Parcel {
            scans: vec![scan(None, "dock"), scan(None, "van")],
            ..parcel(None, "b")
        },
        parcel(None, "c"),
        parcel(None, "d"),
    ];
    let mut graph = new_order(&children);

    let outcomes = vec![key(7), wrote(1), key(8), wrote(2), wrote(2)];
    let ran = run(&mut graph, DialectId::Postgres, outcomes).expect("it runs");

    assert_eq!(
        ran[1..].iter().map(short).collect::<Vec<_>>(),
        [
            "INSERT parcels (code, order_id) ('a', 7)",
            "INSERT parcels (code, order_id) ('b', 7) RETURNING id",
            "INSERT scans (place, of) ('dock', 8), ('van', 8)",
            "INSERT parcels (code, order_id) ('c', 7), ('d', 7)",
        ]
    );
}

#[test]
fn a_batch_is_split_at_the_parameter_limit_of_the_dialect() {
    for dialect in [DialectId::Sqlite, DialectId::MySql, DialectId::Postgres] {
        let most = dialect.max_params() / 2;
        let children: Vec<_> = (0..=most).map(|_| parcel(None, "a")).collect();
        let mut graph = under_order(|graph, order| {
            insert_children::<Parcels, _, _>(graph, order, &parcels(), &children)
        });

        let full = u64::try_from(most).expect("a small count");
        let ran = run(&mut graph, dialect, vec![wrote(1), wrote(full), wrote(1)]).expect("it runs");
        let rows: Vec<_> = ran[1..]
            .iter()
            .map(|statement| match statement {
                Statement::Insert(insert) => insert.rows.len(),
                other => panic!("expected an insert, not {other:?}"),
            })
            .collect();

        assert_eq!(rows, [most, 1], "{dialect:?}");
    }
}

#[test]
fn a_batch_that_wrote_another_number_of_rows_is_an_error() {
    let batch = || new_order(&[parcel(None, "a"), parcel(None, "b")]);

    assert_eq!(
        refused(&mut batch(), vec![key(7), wrote(1)]),
        WriteError::NotFound {
            table: Parcels::TABLE
        }
    );
    assert!(matches!(
        run(&mut batch(), DialectId::Sqlite, vec![key(7), wrote(3)]),
        Err(ResultError::TooManyRows)
    ));
}

#[test]
fn only_new_children_are_inserted_under_a_stored_row() {
    let children = [parcel(Some(5), "a"), parcel(None, "b"), parcel(None, "c")];
    let adding = || {
        under_order(|graph, order| {
            insert_new_children::<Parcels, _, _>(graph, order, &parcels(), &children)
        })
    };

    assert_eq!(
        below(&mut adding(), DialectId::Sqlite, vec![key(5), wrote(2)]),
        [
            "SELECT id FROM parcels WHERE id = 5 AND order_id = 7",
            "INSERT parcels (code, order_id) ('b', 7), ('c', 7)",
        ]
    );
    assert_eq!(
        refused(&mut adding(), vec![wrote(1), rows(Vec::new())]),
        WriteError::NotFound {
            table: Parcels::TABLE
        }
    );
}

#[test]
fn an_updated_child_must_be_stored_under_its_parent() {
    let update = |children: &[Parcel]| {
        under_order(|graph, order| {
            update_children::<Parcels, _, _>(graph, order, &parcels(), children)
        })
    };

    assert_eq!(
        below(
            &mut update(&[parcel(Some(5), "a")]),
            DialectId::Sqlite,
            vec![wrote(1)]
        ),
        ["UPDATE parcels SET code = 'a' WHERE id = 5 AND order_id = 7"]
    );
    assert_eq!(
        refused(
            &mut update(&[parcel(Some(5), "a")]),
            vec![wrote(1), wrote(0)]
        ),
        WriteError::NotFound {
            table: Parcels::TABLE
        }
    );
    assert!(below(&mut update(&[]), DialectId::Sqlite, Vec::new()).is_empty());
    assert_eq!(
        refused_children(|graph, order| {
            update_children::<Parcels, _, _>(graph, order, &parcels(), &[parcel(None, "a")])
        }),
        Some(WriteError::NoKey {
            table: Parcels::TABLE
        })
    );
}

#[test]
fn saved_children_are_updated_by_their_key_and_inserted_without_one() {
    let children = [
        parcel(None, "new"),
        Parcel {
            scans: vec![scan(None, "van"), scan(Some(9), "dock")],
            ..parcel(Some(5), "old")
        },
    ];
    let mut graph = under_order(|graph, order| {
        save_children::<Parcels, _, _>(graph, order, &parcels(), &children)
    });

    let outcomes = vec![wrote(1), wrote(1), wrote(1), wrote(1)];

    assert_eq!(
        below(&mut graph, DialectId::MySql, outcomes),
        [
            "UPDATE parcels SET code = 'old' WHERE id = 5 AND order_id = 7",
            "UPDATE scans SET place = 'dock' WHERE id = 9 AND of = 5",
            "INSERT scans (place, of) ('van', 5)",
            "INSERT parcels (code, order_id) ('new', 7)",
        ]
    );
}

#[test]
fn an_optional_child_is_written_as_a_list_of_at_most_one() {
    let save = |child: Option<Parcel>| {
        let mut graph = under_order(|graph, order| {
            save_children::<Parcels, _, _>(graph, order, &parcels(), child.as_slice())
        });
        let outcomes = child.iter().map(|_| wrote(1)).collect();

        below(&mut graph, DialectId::Sqlite, outcomes)
    };

    assert!(save(None).is_empty());
    assert_eq!(
        save(Some(parcel(None, "a"))),
        ["INSERT parcels (code, order_id) ('a', 7)"]
    );
}

#[test]
fn only_children_with_a_supplied_key_that_no_row_has_are_inserted() {
    let marked = ScannedLine {
        scans: vec![scan(Some(9), "dock")],
        ..line(1)
    };
    let found = row(vec![Value::I64(7), Value::I32(1)]);
    let mut graph = under_order(|graph, order| {
        insert_new_children::<Lines, _, _>(graph, order, &lines(), &[marked, line(2), line(3)])
    });

    let outcomes = vec![found, rows(Vec::new()), rows(Vec::new()), wrote(2)];

    assert_eq!(
        below(&mut graph, DialectId::Sqlite, outcomes),
        [
            "SELECT order_id, number FROM lines WHERE number = 1 AND order_id = 7",
            "SELECT order_id, number FROM lines WHERE number = 2 AND order_id = 7",
            "SELECT order_id, number FROM lines WHERE number = 3 AND order_id = 7",
            "INSERT lines (number, order_id) (2, 7), (3, 7)",
        ]
    );
}

fn save_lines(children: &[ScannedLine]) -> Graph {
    under_order(|graph, order| save_children::<Lines, _, _>(graph, order, &lines(), children))
}

#[test]
fn a_child_with_a_supplied_key_is_inserted_when_no_row_matched() {
    let mut graph = save_lines(&[line(1), line(2), line(3)]);

    let outcomes = vec![wrote(0), wrote(1), wrote(0), wrote(2)];

    assert_eq!(
        below(&mut graph, DialectId::Sqlite, outcomes),
        [
            "UPDATE lines SET sku = 'pen' WHERE number = 1 AND order_id = 7",
            "UPDATE lines SET sku = 'pen' WHERE number = 2 AND order_id = 7",
            "UPDATE lines SET sku = 'pen' WHERE number = 3 AND order_id = 7",
            "INSERT lines (number, order_id) (1, 7), (3, 7)",
        ]
    );

    let mut graph = save_lines(&[line(1)]);

    assert_eq!(
        below(&mut graph, DialectId::Sqlite, vec![wrote(1)]).len(),
        1,
        "nothing is left to insert"
    );
}

#[test]
fn the_rows_below_a_child_follow_what_became_of_it() {
    let children = || {
        let scans = vec![scan(Some(9), "dock"), scan(None, "van")];

        [ScannedLine { number: 1, scans }]
    };
    let update = "UPDATE lines SET sku = 'pen' WHERE number = 1 AND order_id = 7";

    assert_eq!(
        below(
            &mut save_lines(&children()),
            DialectId::Sqlite,
            vec![wrote(1), wrote(1), wrote(1)]
        ),
        [
            update,
            "UPDATE scans SET place = 'dock' WHERE id = 9 AND of = 1",
            "INSERT scans (place, of) ('van', 1)",
        ]
    );
    assert_eq!(
        below(
            &mut save_lines(&children()),
            DialectId::Sqlite,
            vec![wrote(0), wrote(1), wrote(2)]
        ),
        [
            update,
            "INSERT lines (number, order_id) (1, 7)",
            "INSERT scans (place, of) ('dock', 1), ('van', 1)",
        ]
    );
}

/// A line without a number, which only the application can supply.
struct Unnumbered;

impl KeyedModel<Lines> for Unnumbered {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(&0_i64);

        Err(KeyError::Missing)
    }
}

impl NestedInsert<Lines> for Unnumbered {
    fn insert_into(&self, _: &mut Graph, _: &[Link]) -> Result<NodeId, ResultError> {
        panic!("a line without a number is refused")
    }
}

#[test]
fn a_child_without_the_key_the_application_supplies_is_refused() {
    assert_eq!(
        refused_children(|graph, order| {
            insert_new_children::<Lines, _, _>(graph, order, &lines(), &[Unnumbered])
        }),
        Some(WriteError::NoKey {
            table: Lines::TABLE
        })
    );
}
