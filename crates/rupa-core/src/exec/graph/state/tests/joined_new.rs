//! Joined rows that an update finds not to be stored: inserted with `insert`,
//! and refused with `update` alone.

use super::nested::{Field, Parcel, Parcels, below, field, parcel, parcels, short};
use super::*;
use crate::capability::CanInsert;
use crate::model::{
    delete_children, insert_joined, insert_new_joined, joined_beside, save_children, stored_joined,
    update_joined,
};

const CUSTOMER: &[(&str, &str)] = &[("id", "customer_id")];
const OWNER: &[(&str, &str)] = &[("id", "owner_id")];

/// Steps of an order, keyed by a code the application supplies. Each is owned
/// by an order.
struct Steps;

impl Relation for Steps {
    const TABLE: TableRef = TableRef::new("steps");
    const ID_COLUMNS: &'static [&'static str] = &["code"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column("code", SqlType::I64).primary_key(),
        column("order_id", SqlType::I64),
        column("owner_id", SqlType::I64),
    ];
}

impl CanInsert for Steps {}

/// A step that joins its owner with `insert, update`, or with `update` alone.
struct Step {
    owner: Order,
    inserts: bool,
}

impl KeyedModel<Steps> for Step {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(&4_i64);

        Ok(())
    }
}

impl NestedInsert<Steps> for Step {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let mut links = links.to_vec();

        if self.inserts {
            insert_joined::<Orders, Steps, _>(graph, &mut links, OWNER, Some(&self.owner))?;
        }

        Ok(graph.insert::<Steps>([("code", ValueRef::I64(4))], &links))
    }
}

impl NestedUpdate<Steps> for Step {
    fn update_in(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        let step = graph.update::<Steps>(|key| self.write_key(key), [], links)?;

        match self.inserts {
            true => save_joined::<Steps>(graph, step, OWNER, &self.owner).map(drop)?,
            false => update_joined::<Orders, _>(graph, step, OWNER, Some(&self.owner))?,
        }

        Ok(step)
    }
}

/// Rooms, keyed by a site the application supplies and an identity.
struct Rooms;

impl Relation for Rooms {
    const TABLE: TableRef = TableRef::new("rooms");
    const ID_COLUMNS: &'static [&'static str] = &["site", "id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column("site", SqlType::I64).primary_key(),
        column("id", SqlType::I64)
            .primary_key()
            .generated(Generated::Identity),
    ];
}

impl CanInsert for Rooms {}

/// A new room of the site 5.
struct NewRoom;

impl KeyedModel<Rooms> for NewRoom {
    fn write_key<'k>(&'k self, key: &mut KeyWriter<'k>) -> Result<(), KeyError> {
        key.scalar(&5_i64);

        Err(KeyError::Missing)
    }
}

impl NestedInsert<Rooms> for NewRoom {
    fn insert_into(&self, graph: &mut Graph, links: &[Link]) -> Result<NodeId, ResultError> {
        Ok(graph.insert::<Rooms>([("site", ValueRef::I64(5))], links))
    }
}

/// Writes `row`, joined with `insert, update` by the updated row `base` of
/// `B`, and returns that row as it is then.
fn save_joined<B: Relation>(
    graph: &mut Graph,
    base: NodeId,
    link: &'static [(&'static str, &'static str)],
    row: &Order,
) -> Result<NodeId, ResultError> {
    let mut links = Vec::new();

    insert_new_joined::<Orders, B, _>(graph, &mut links, link, Some(row))?;

    let base = graph.refer(base, &links);

    update_joined::<Orders, _>(graph, base, link, stored_joined(Some(row))?)?;

    Ok(base)
}

/// Updates the columns `set` of the order 7, which joins `row`.
fn saving(set: &[&'static str], row: &Order) -> Graph {
    let mut graph = Graph::default();
    let base = update_order(&mut graph, set, &[]);

    save_joined::<Orders>(&mut graph, base, CUSTOMER, row).expect("a row");

    graph
}

/// Saves the order 7 with the one step it lists.
fn saving_step(owner: Order, inserts: bool) -> Graph {
    let steps: Field = field(Steps::TABLE, &[("id", "order_id")]);
    let mut graph = Graph::default();
    let base = update_order(&mut graph, &["note"], &[]);

    save_children::<Steps, _, _>(&mut graph, base, &steps, &[Step { owner, inserts }])
        .expect("a step");

    graph
}

fn new() -> Order {
    order(None, Vec::new())
}

fn wrote(rows: u64) -> Outcome {
    Outcome::Affected(rows)
}

fn key(id: i64) -> Outcome {
    row(vec![Value::I64(id)])
}

#[test]
fn a_new_joined_row_is_inserted_and_then_referred_to() {
    let base = "UPDATE orders SET note = 'gift' WHERE id = 7";
    let refers = "UPDATE orders SET customer_id = 3 WHERE id = 7";

    for (dialect, outcomes, inserts) in [
        (
            DialectId::Sqlite,
            vec![wrote(1), key(3), wrote(1)],
            vec!["INSERT orders (note) ('gift') RETURNING id"],
        ),
        (
            DialectId::MySql,
            vec![wrote(1), wrote(1), key(3), wrote(1)],
            vec![
                "INSERT orders (note) ('gift')",
                "SELECT id FROM orders WHERE id = LAST_INSERT_ID()",
            ],
        ),
    ] {
        let ran = run(&mut saving(&["note"], &new()), dialect, outcomes).expect("it runs");
        let expected: Vec<_> = [base].into_iter().chain(inserts).chain([refers]).collect();

        assert_eq!(ran.iter().map(short).collect::<Vec<_>>(), expected);
    }
}

#[test]
fn a_new_joined_row_is_inserted_with_its_own_rows() {
    let ran = run(
        &mut saving(&["note"], &order(None, lines(1))),
        DialectId::Sqlite,
        vec![wrote(1), key(3), wrote(1), wrote(1)],
    )
    .expect("it runs");

    assert_eq!(
        ran[1..].iter().map(short).collect::<Vec<_>>(),
        [
            "INSERT orders (note) ('gift') RETURNING id",
            "INSERT lines (number, sku, order_id) (0, 'pen', 3)",
            "UPDATE orders SET customer_id = 3 WHERE id = 7",
        ]
    );
}

#[test]
fn every_part_of_a_new_key_is_referred_to() {
    const ROOM: &[(&str, &str)] = &[("site", "owner_id"), ("id", "customer_id")];

    let mut graph = Graph::default();
    let mut links = Vec::new();
    let base = update_order(&mut graph, &["note"], &[]);

    insert_new_joined::<Rooms, Orders, _>(&mut graph, &mut links, ROOM, Some(&NewRoom))
        .expect("a room");
    graph.refer(base, &links);

    assert_eq!(
        below(
            &mut graph,
            DialectId::MySql,
            vec![wrote(1), key(3), wrote(1)]
        ),
        [
            "INSERT rooms (site) (5)",
            "SELECT id FROM rooms WHERE site = 5 AND id = LAST_INSERT_ID()",
            "UPDATE orders SET owner_id = 5, customer_id = 3 WHERE id = 7",
        ]
    );
}

#[test]
fn nothing_is_inserted_for_a_row_that_does_not_exist() {
    let not_found = WriteError::NotFound {
        table: Orders::TABLE,
    };

    assert_eq!(
        refused(&mut saving(&["note"], &new()), vec![wrote(0)]),
        not_found
    );
    assert_eq!(
        refused(&mut saving(&[], &new()), vec![rows(Vec::new())]),
        not_found
    );
}

#[test]
fn a_row_with_nothing_else_to_set_is_looked_for_first() {
    let ran = run(
        &mut saving(&[], &new()),
        DialectId::Sqlite,
        vec![key(7), key(3), wrote(1)],
    )
    .expect("it runs");

    assert_eq!(
        ran.iter().map(short).collect::<Vec<_>>(),
        [
            "SELECT id FROM orders WHERE id = 7",
            "INSERT orders (note) ('gift') RETURNING id",
            "UPDATE orders SET customer_id = 3 WHERE id = 7",
        ]
    );
}

#[test]
fn a_listed_row_adds_one_joined_row_whether_it_is_stored_or_not() {
    let find = "SELECT code FROM steps WHERE code = 4 AND order_id = 7";
    let owner = "INSERT orders (note) ('gift') RETURNING id";
    let found = row(vec![Value::I64(4)]);

    assert_eq!(
        below(
            &mut saving_step(new(), true),
            DialectId::Sqlite,
            vec![found, key(3), wrote(1)]
        ),
        [
            find,
            owner,
            "UPDATE steps SET owner_id = 3 WHERE code = 4 AND order_id = 7",
        ]
    );
    assert_eq!(
        below(
            &mut saving_step(new(), true),
            DialectId::Sqlite,
            vec![rows(Vec::new()), key(3), wrote(1)]
        ),
        [
            find,
            owner,
            "INSERT steps (code, order_id, owner_id) (4, 7, 3)",
        ]
    );
}

#[test]
fn a_listed_row_that_turns_out_stored_refuses_a_new_row_it_only_updates() {
    let mut stored = saving_step(new(), false);
    let mut missing = saving_step(new(), false);
    let found = row(vec![Value::I64(4)]);

    assert!(stored.ensure_runnable(DialectId::Sqlite).is_ok());
    assert_eq!(
        refused(&mut stored, vec![wrote(1), found]),
        WriteError::NoKey {
            table: Orders::TABLE
        }
    );
    assert_eq!(
        below(
            &mut missing,
            DialectId::Sqlite,
            vec![rows(Vec::new()), wrote(1)]
        )[1],
        "INSERT steps (code, order_id) (4, 7)"
    );
}

#[test]
fn another_join_by_the_same_column_is_checked_against_the_new_row() {
    let mut graph = Graph::default();
    let base = update_order(&mut graph, &["note"], &[]);
    let base = save_joined::<Orders>(&mut graph, base, CUSTOMER, &new()).expect("a row");

    update_joined::<Orders, _>(
        &mut graph,
        base,
        CUSTOMER,
        Some(&order(Some(2), Vec::new())),
    )
    .expect("a row");

    assert_eq!(
        refused(&mut graph, vec![wrote(1), key(3), wrote(1)]),
        WriteError::NotLinked {
            table: Orders::TABLE
        }
    );
}

#[test]
fn a_deletion_keeps_the_joined_row_inserted_before_it() {
    const PINNED: &[(&str, &str)] = &[("id", "customer_id")];

    let pinned = parcel(None, "new");
    let mut graph = Graph::default();
    let mut links = Vec::new();
    let base = update_order(&mut graph, &["note"], &[]);

    insert_new_joined::<Parcels, Orders, _>(&mut graph, &mut links, PINNED, Some(&pinned))
        .expect("a parcel");

    let base = graph.refer(base, &links);
    let beside = joined_beside::<Parcels, Parcels, _>(PINNED, Some(&pinned)).expect("a parcel");

    delete_children::<Parcels, _, Parcel>(
        &mut graph,
        base,
        &parcels(),
        &[parcel(Some(5), "listed")],
        [beside],
    )
    .expect("a list");

    let outcomes = vec![key(3), wrote(1), wrote(1)];

    assert_eq!(
        below(&mut graph, DialectId::Sqlite, outcomes)[2],
        "DELETE parcels WHERE order_id = 7 AND NOT id = 3 AND NOT id IN (5)"
    );
}

#[test]
#[should_panic(expected = "finds its row by")]
fn a_column_a_row_is_found_by_is_never_changed() {
    let mut graph = Graph::default();
    let base = update_order(&mut graph, &["note"], &[]);
    let link = Link {
        column: "id",
        value: Input::Value(Value::I64(8)),
    };

    graph.refer(base, &[link]);
}
