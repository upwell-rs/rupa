//! `#[entity(foreign_key(..))]`: foreign keys of several columns onto a
//! composite key, in the schema and as declared relations for joins.

use rupa::core::ir::TableRef;
use rupa::core::schema::{ForeignKey, Table};
use rupa::prelude::*;
use rupa::{KeyReference, Postgres, Reference, VarChar};

/// A setting, keyed by its stack and its own key.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "items")]
pub struct Item {
    #[id]
    stack: VarChar<64>,
    #[id]
    key: VarChar<255>,
    value: String,
}

/// A revision of an item, which references the item by both parts.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "revisions",
    foreign_key(fields = (item_stack, item_key), references = Item, relation = item)
)]
pub struct Revision {
    #[id(generated)]
    id: i64,
    item_stack: VarChar<64>,
    #[column(name = "item")]
    item_key: VarChar<255>,
    body: String,
}

/// A link that may point at an item: both parts nullable.
#[derive(Debug, Clone, PartialEq, Entity)]
#[rupa(crate = rupa::core)]
#[entity(
    table = "links",
    foreign_key(fields = (stack, key), references = Item, relation = target)
)]
pub struct Link {
    #[id]
    id: i64,
    stack: Option<VarChar<64>>,
    key: Option<VarChar<255>>,
}

rupa::table!(
    Members = "members" {
        #[id]
        team: i64,
        #[id]
        user: i64,
    }
);

/// A grant to a team member: references a composite `table!` marker.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "grants",
    foreign_key(fields = (team, user), references = Members, relation = member)
)]
pub struct Grant {
    #[id]
    id: i64,
    team: i64,
    user: i64,
}

fn from<R>(q: &Query<R>) -> String {
    let sql = rupa_sql::render_query(q, &Postgres).expect("render").sql;

    sql[sql.find(" FROM ").expect("a select") + 1..].to_owned()
}

fn items() -> Reference {
    Reference {
        table: TableRef::new("items"),
        columns: &["stack", "key"],
    }
}

#[test]
fn a_composite_foreign_key_is_in_the_relation_and_its_table() {
    let table = Table::of::<Revision>();

    assert_eq!(
        <Revision as rupa::Relation>::KEY_REFERENCES,
        [KeyReference {
            columns: &["item_stack", "item"],
            references: items(),
        }]
    );
    assert_eq!(
        table.foreign_keys,
        [ForeignKey::new(["item_stack", "item"], items())]
    );
    assert!(
        <Revision as rupa::Relation>::COLUMNS
            .iter()
            .all(|c| c.references.is_none()),
        "no single column references the key"
    );
    assert_eq!(
        Table::of::<Grant>().foreign_keys,
        [ForeignKey::to::<Members>(["team", "user"])]
    );
    assert_eq!(Table::of::<Link>().foreign_keys.len(), 1);
}

#[test]
fn a_composite_relation_joins_on_every_part_in_either_direction() {
    let forward = select::<Item>().join::<Revision>().inner().all();
    let reverse = select::<Revision>().join::<Item>().left().all();
    let via = select::<Link>()
        .join::<Item>()
        .inner_via(Link::target())
        .all();

    assert_eq!(
        from(&forward),
        r#"FROM "items" AS "t0" INNER JOIN "revisions" AS "t1" ON "t1"."item_stack" = "t0"."stack" AND "t1"."item" = "t0"."key""#
    );
    assert_eq!(
        from(&reverse),
        r#"FROM "revisions" AS "t0" LEFT JOIN "items" AS "t1" ON "t0"."item_stack" = "t1"."stack" AND "t0"."item" = "t1"."key""#
    );
    assert!(
        from(&via).ends_with(r#"ON "t0"."stack" = "t1"."stack" AND "t0"."key" = "t1"."key""#),
        "{}",
        from(&via)
    );
}
