//! `#[derive(Model)]`: the `SELECT` a model reads, and its builder.

use rupa::prelude::*;
use rupa::{FromRow, Postgres, SqlType, Value};

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users")]
pub struct User {
    #[id]
    id: i64,
    name: String,
    #[column(references = User, relation = manager)]
    manager_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "orders")]
pub struct Order {
    #[id]
    id: i64,
    #[column(references = User)]
    user_id: i64,
    #[column(name = "reviewer", references = User, relation = reviewer)]
    reviewed_by: Option<i64>,
    placed: i64,
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "lines")]
pub struct Line {
    #[id]
    id: i64,
    #[column(references = Order)]
    order_id: i64,
    qty: i32,
}

rupa::table!(
    /// A table with no row type.
    pub Accounts = "accounts" {
        #[id] id: i64,
        nick: Option<String>,
    }
);

/// A user's id and name.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User)]
pub struct Brief {
    id: i64,
    name: String,
}

/// A user with their manager, who may have none.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User)]
pub struct Managed {
    name: String,
    #[left_join(via = User::manager)]
    manager: Option<Brief>,
}

/// An order with its customer, its reviewer and a line.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, left_join = Line)]
pub struct Summary {
    id: i64,
    #[from(placed)]
    when: i64,
    #[from(Line::qty)]
    qty: Option<i32>,
    #[inner_join(via = Order::user)]
    customer: Managed,
    #[left_join(via = Order::reviewer)]
    reviewer: Option<User>,
}

rupa::table!(
    /// A table whose every column may be `NULL`: no presence column.
    pub Notes = "notes" {
        note: Option<String>,
    }
);

/// A public model of a table with no presence column, never left-joined.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Notes)]
pub struct NoteText {
    note: Option<String>,
}

/// A model of a `table!` marker.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Accounts)]
pub struct Nick {
    id: i64,
    nick: Option<String>,
}

/// A line with its order, joined through the one declared relation, and
/// the order's customer.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Line, inner_join = Order as order)]
pub struct LineOf {
    qty: i32,
    #[from(Order::placed)]
    placed: i64,
    #[inner_join(via = Order::user)]
    customer: Brief,
}

/// A line joined to its order through the one declared relation, which
/// the line holds.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Line)]
pub struct LineOrder {
    id: i64,
    #[inner_join]
    order: Order,
}

/// Each order with its lines counted and summed, through a global join.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, left_join = Line)]
pub struct OrderTotals {
    id: i64,
    #[count(Line::id)]
    lines: i64,
    #[sum(Line::qty)]
    items: Option<i64>,
    #[count]
    rows: i64,
}

/// Lines per customer: grouped by the joined customer's key, as no column
/// of the order is read.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, left_join = Line)]
pub struct PerCustomer {
    #[inner_join(via = Order::user)]
    customer: Brief,
    #[count_distinct(Line::order_id)]
    orders: i64,
}

/// Orders per `placed` value, grouped by the `#[group_by]` field only.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order)]
pub struct PerPlaced {
    #[group_by(placed)]
    placed: i64,
    #[count]
    orders: i64,
    #[min(id)]
    first: Option<i64>,
}

/// Every line in one row.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Line)]
pub struct LineTotals {
    #[count]
    lines: i64,
    #[avg(qty)]
    mean: Option<f64>,
    #[max(qty)]
    most: Option<i32>,
}

fn sql<R>(q: &Query<R>) -> String {
    rupa_sql::render_query(q, &Postgres).expect("render").sql
}

#[test]
fn a_model_reads_its_own_columns() {
    assert_eq!(
        sql(&select::<Brief>().all()),
        r#"SELECT "id", "name" FROM "users""#
    );
    assert_eq!(
        sql(&select::<Nick>().all()),
        r#"SELECT "id", "nick" FROM "accounts""#
    );
}

#[test]
fn joined_fields_join_their_parts_in_field_order() {
    assert_eq!(
        sql(&select::<Summary>().all()),
        concat!(
            r#"SELECT "t0"."id", "t0"."placed", "t1"."qty", "t2"."name", "t3"."id", "t3"."id", "t3"."name", "#,
            r#""t4"."id", "t4"."id", "t4"."name", "t4"."manager_id" "#,
            r#"FROM "orders" AS "t0" LEFT JOIN "lines" AS "t1" ON "t1"."order_id" = "t0"."id" "#,
            r#"INNER JOIN "users" AS "t2" ON "t0"."user_id" = "t2"."id" "#,
            r#"LEFT JOIN "users" AS "t3" ON "t2"."manager_id" = "t3"."id" "#,
            r#"LEFT JOIN "users" AS "t4" ON "t0"."reviewer" = "t4"."id""#
        )
    );
}

#[test]
fn global_joins_and_inferred_relations() {
    assert_eq!(
        sql(&select::<LineOf>().all()),
        concat!(
            r#"SELECT "t0"."qty", "t1"."placed", "t2"."id", "t2"."name" "#,
            r#"FROM "lines" AS "t0" INNER JOIN "orders" AS "t1" ON "t0"."order_id" = "t1"."id" "#,
            r#"INNER JOIN "users" AS "t2" ON "t1"."user_id" = "t2"."id""#
        )
    );
}

#[test]
fn closures_read_the_model_handles() {
    let q = select::<Summary>()
        .filter(|s| s.customer.manager.name.eq("Ada").and(s.qty.gt(2)))
        .filter(|s| s.reviewer.name.eq("Bo"))
        .order_by(|s| s.when.desc())
        .limit(10)
        .all();
    let text = sql(&q);

    assert!(
        text.ends_with(concat!(
            r#"WHERE "t3"."name" = $1 AND "t1"."qty" > $2 AND "t4"."name" = $3 "#,
            r#"ORDER BY "t0"."placed" DESC LIMIT $4"#
        )),
        "{text}"
    );

    let q = select::<LineOf>()
        .filter(|l| l.order.id.eq(7_i64))
        .filter(|_| Line::QTY.gt(1))
        .all();
    let text = sql(&q);

    assert!(
        text.ends_with(r#"WHERE "t1"."id" = $1 AND "t0"."qty" > $2"#),
        "{text}"
    );
}

#[test]
fn a_joined_field_follows_the_reference_its_parent_holds() {
    assert_eq!(
        sql(&select::<LineOrder>().all()),
        concat!(
            r#"SELECT "t0"."id", "t1"."id", "t1"."user_id", "t1"."reviewer", "t1"."placed" "#,
            r#"FROM "lines" AS "t0" INNER JOIN "orders" AS "t1" ON "t0"."order_id" = "t1"."id""#
        )
    );
}

#[test]
fn an_entity_is_the_trivial_model() {
    fn generic<E: Entity>() -> Query<Vec<E>> {
        select::<E>().all()
    }

    assert_eq!(sql(&generic::<Line>()), sql(&select::<Line>().all()));
}

#[test]
fn a_row_decodes_into_nested_parts() {
    let row: Vec<Value> = vec![
        Value::I64(1),
        Value::I64(100),
        Value::Null(SqlType::I32),
        Value::Text("cust".into()),
        Value::I64(7),
        Value::I64(7),
        Value::Text("boss".into()),
        Value::Null(SqlType::I64),
        Value::Null(SqlType::I64),
        Value::Null(SqlType::Text),
        Value::Null(SqlType::I64),
    ];
    let expected = Summary {
        id: 1,
        when: 100,
        qty: None,
        customer: Managed {
            name: "cust".into(),
            manager: Some(Brief {
                id: 7,
                name: "boss".into(),
            }),
        },
        reviewer: None,
    };

    assert_eq!(Summary::from_row(&row).expect("a summary"), expected);
}

#[test]
fn a_model_of_a_table_without_a_presence_column_builds() {
    use rupa::__macro_support::{Part, Plan, ResultError, Row, SourceId};

    let presence: fn(&mut Plan, SourceId) = <NoteText as Part>::presence;
    let present: fn(&dyn Row, usize) -> Result<bool, ResultError> = <NoteText as Part>::present;

    let _ = (presence, present);
    assert_eq!(
        sql(&select::<NoteText>().all()),
        r#"SELECT "note" FROM "notes""#
    );
}

#[test]
fn aggregate_fields_group_by_the_keys_of_what_the_model_reads() {
    assert_eq!(
        sql(&select::<OrderTotals>().all()),
        concat!(
            r#"SELECT "t0"."id", COUNT("t1"."id"), CAST(SUM("t1"."qty") AS bigint), COUNT(*) "#,
            r#"FROM "orders" AS "t0" LEFT JOIN "lines" AS "t1" ON "t1"."order_id" = "t0"."id" "#,
            r#"GROUP BY "t0"."id""#
        )
    );
    assert_eq!(
        sql(&select::<PerCustomer>().all()),
        concat!(
            r#"SELECT "t2"."id", "t2"."name", COUNT(DISTINCT "t1"."order_id") "#,
            r#"FROM "orders" AS "t0" LEFT JOIN "lines" AS "t1" ON "t1"."order_id" = "t0"."id" "#,
            r#"INNER JOIN "users" AS "t2" ON "t0"."user_id" = "t2"."id" "#,
            r#"GROUP BY "t2"."id""#
        )
    );
    assert_eq!(
        sql(&select::<PerPlaced>().all()),
        r#"SELECT "placed", COUNT(*), MIN("id") FROM "orders" GROUP BY "placed""#
    );
    assert_eq!(
        sql(&select::<LineTotals>().all()),
        r#"SELECT COUNT(*), AVG(CAST("qty" AS double precision)), MAX("qty") FROM "lines""#
    );
}

#[test]
fn a_model_of_aggregates_only_exists_over_no_rows() {
    assert_eq!(
        sql(&select::<LineTotals>().exists()),
        r#"SELECT EXISTS (SELECT COUNT(*) FROM "lines")"#
    );
    assert_eq!(
        sql(&select::<Brief>().exists()),
        r#"SELECT EXISTS (SELECT 1 FROM "users")"#
    );
}

#[test]
fn having_and_order_by_take_aggregate_fields() {
    let q = select::<OrderTotals>()
        .filter(|o| o.id.gt(1_i64))
        .having(|o| o.lines.gt(2).and(o.items.is_not_null()))
        .order_by(|o| o.lines.desc())
        .all();
    let text = sql(&q);

    assert!(
        text.ends_with(concat!(
            r#"WHERE "t0"."id" > $1 GROUP BY "t0"."id" "#,
            r#"HAVING COUNT("t1"."id") > $2 AND CAST(SUM("t1"."qty") AS bigint) IS NOT NULL "#,
            r#"ORDER BY COUNT("t1"."id") DESC"#
        )),
        "{text}"
    );

    let q = select::<Brief>().having(|_| count_all().gt(1)).all();

    assert_eq!(
        sql(&q),
        r#"SELECT "id", "name" FROM "users" GROUP BY "id" HAVING COUNT(*) > $1"#
    );
}

#[test]
fn an_aggregate_row_decodes_by_position() {
    let row: Vec<Value> = vec![
        Value::I64(3),
        Value::I64(2),
        Value::Null(SqlType::I64),
        Value::I64(2),
    ];
    let expected = OrderTotals {
        id: 3,
        lines: 2,
        items: None,
        rows: 2,
    };

    assert_eq!(OrderTotals::from_row(&row).expect("totals"), expected);
}
