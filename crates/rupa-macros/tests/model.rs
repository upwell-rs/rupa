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

/// The fields of a form, a JSON document: the name a handle struct of
/// `Form` would take.
#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct FormFields {
    labels: Vec<String>,
}

/// An entity whose column's type is named `{Entity}Fields`.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "forms")]
pub struct Form {
    #[id]
    id: i64,
    #[column(json)]
    fields: Option<FormFields>,
}

/// A model, also `Form`, whose field's type is named `{Model}Fields`.
mod form {
    use rupa::prelude::*;

    use super::FormFields;

    /// A form's fields.
    #[derive(Debug, Clone, PartialEq, Model)]
    #[model(entity = super::Form)]
    pub struct Form {
        pub fields: Option<FormFields>,
    }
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

    let q = select::<OrderTotals>()
        .filter(|o| o.id.gt(1_i64).and(Order::PLACED.lt(5_i64)))
        .having(|o| o.rows.gt(2).and(Order::USER_ID.eq(3_i64)))
        .order_by(|o| o.items.asc())
        .all();
    let text = sql(&q);

    assert!(
        text.ends_with(concat!(
            r#"WHERE "t0"."id" > $1 AND "t0"."placed" < $2 GROUP BY "t0"."id" "#,
            r#"HAVING COUNT(*) > $3 AND "t0"."user_id" = $4 "#,
            r#"ORDER BY CAST(SUM("t1"."qty") AS bigint) ASC"#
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

#[query(
    filter = customer::manager::name == $boss && qty > 2,
    order_by = customer::name,
    order_by = when desc,
    limit = 10
)]
fn summaries_under(boss: &str) -> Vec<Summary>;

#[query(filter = order::id == $order)]
fn lines_of(order: i64) -> Vec<LineOf>;

#[query(filter = id > 1, having = lines > 2 && !(items is_null), order_by = lines desc)]
fn busy_orders() -> Vec<OrderTotals>;

#[test]
fn a_query_reads_the_model_its_return_type_names() {
    assert_eq!(
        sql(&summaries_under("Ada")),
        sql(&select::<Summary>()
            .filter(|s| s.customer.manager.name.eq("Ada").and(s.qty.gt(2)))
            .order_by(|s| s.customer.name.asc())
            .order_by(|s| s.when.desc())
            .limit(10)
            .all())
    );
    assert_eq!(
        sql(&lines_of(7)),
        sql(&select::<LineOf>().filter(|l| l.order.id.eq(7_i64)).all())
    );
}

#[test]
fn a_query_groups_a_model_with_aggregates() {
    let text = sql(&busy_orders());

    assert!(
        text.ends_with(concat!(
            r#"WHERE "t0"."id" > $1 GROUP BY "t0"."id" "#,
            r#"HAVING COUNT("t1"."id") > $2 AND NOT (CAST(SUM("t1"."qty") AS bigint) IS NULL) "#,
            r#"ORDER BY COUNT("t1"."id") DESC"#
        )),
        "{text}"
    );
}

#[query(order_by = customer::name, order_by = id, page = $page)]
fn summary_pages(page: Page) -> Paged<Summary>;

#[query(order_by = customer::name, order_by = id, after = $after, limit = 2)]
fn summaries_after(after: Option<&Cursor>) -> CursorPage<Summary>;

#[test]
fn a_query_pages_a_model() {
    assert_eq!(
        sql(&summary_pages(Page::new(2, 10))),
        sql(&select::<Summary>()
            .order_by(|s| s.customer.name.asc())
            .order_by(|s| s.id.asc())
            .page(Page::new(2, 10))
            .paged())
    );
    assert_eq!(
        sql(&summaries_after(None)),
        sql(&select::<Summary>()
            .order_by(|s| s.customer.name.asc())
            .order_by(|s| s.id.asc())
            .limit(2)
            .cursor_page())
    );
}

/// An order with its buyer, joined on a condition through the alias that
/// `#[from(buyer::name)]` reads.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Order, inner_join = User as buyer on buyer::id == user_id)]
pub struct Bought {
    id: i64,
    #[from(buyer::name)]
    buyer_name: String,
}

/// A line with its order, joined on a condition naming the order's table.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Line, left_join = Order on Order::id == order_id && Order::placed > 0)]
pub struct LineAt {
    qty: i32,
    #[max(Order::placed)]
    latest: Option<i64>,
}

/// A user with their manager, joined on a condition through the field.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User)]
pub struct Boss {
    name: String,
    #[left_join(on = boss::id == manager_id)]
    boss: Option<Brief>,
}

/// A user and their manager's name: `User` is the base and a global
/// join, so each field pins the source it reads.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User, left_join = User as boss on boss::id == manager_id)]
pub struct Reports {
    #[from(User::name, source = 0)]
    name: String,
    #[from(User::name, source = 1)]
    boss_name: Option<String>,
}

/// [`Reports`], reading the join through its alias.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User, left_join = User as boss on boss::id == manager_id)]
pub struct ReportsByAlias {
    name: String,
    #[from(boss::name)]
    boss_name: Option<String>,
}

/// A DSL function named as a parameter of the generated `Part::plan`.
#[rupa::dsl::function]
pub fn left(s: rupa::dsl::Expr<String>) -> rupa::dsl::Expr<String> {
    rupa::dsl::Expr::call("lower", [s])
}

/// A user with a manager of the same name, joined on a condition that
/// calls `left`: the user's function, not the generated parameter.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User)]
pub struct Namesake {
    name: String,
    #[left_join(on = boss::id == manager_id && left(boss::name) == left(name))]
    boss: Option<Brief>,
}

#[query(filter = buyer::name == $name)]
fn bought_by(name: &str) -> Vec<Bought>;

#[test]
fn joins_on_a_condition() {
    assert_eq!(
        sql(&select::<Bought>().all()),
        concat!(
            r#"SELECT "t0"."id", "t1"."name" FROM "orders" AS "t0" "#,
            r#"INNER JOIN "users" AS "t1" ON "t1"."id" = "t0"."user_id""#
        )
    );
    assert_eq!(
        sql(&select::<LineAt>().all()),
        concat!(
            r#"SELECT "t0"."qty", MAX("t1"."placed") FROM "lines" AS "t0" "#,
            r#"LEFT JOIN "orders" AS "t1" ON "t1"."id" = "t0"."order_id" AND "t1"."placed" > $1 "#,
            r#"GROUP BY "t0"."id""#
        )
    );
    assert_eq!(
        sql(&select::<Boss>().all()),
        concat!(
            r#"SELECT "t0"."name", "t1"."id", "t1"."id", "t1"."name" FROM "users" AS "t0" "#,
            r#"LEFT JOIN "users" AS "t1" ON "t1"."id" = "t0"."manager_id""#
        )
    );
    assert_eq!(
        sql(&bought_by("Ada")),
        sql(&select::<Bought>().filter(|b| b.buyer.name.eq("Ada")).all())
    );
}

#[test]
fn a_type_named_as_the_handle_struct_is_not_shadowed() {
    assert_eq!(
        sql(&select::<form::Form>().all()),
        r#"SELECT "fields" FROM "forms""#
    );
    assert_eq!(
        sql(&select::<Form>().filter(Form::FIELDS.is_null()).all()),
        r#"SELECT "id", "fields" FROM "forms" WHERE "fields" IS NULL"#
    );
}

#[test]
fn a_join_condition_calls_a_function_named_as_a_generated_parameter() {
    assert_eq!(
        sql(&select::<Namesake>().all()),
        concat!(
            r#"SELECT "t0"."name", "t1"."id", "t1"."id", "t1"."name" FROM "users" AS "t0" "#,
            r#"LEFT JOIN "users" AS "t1" ON "t1"."id" = "t0"."manager_id" "#,
            r#"AND lower("t1"."name") = lower("t0"."name")"#
        )
    );
}

#[query(
    filter = Order::reviewed_by is_null && Order::placed > $after && Line::qty > 1,
    order_by = Order::placed desc
)]
fn unreviewed_after(after: i64) -> Vec<Summary>;

#[query(filter = User::name == $name, order_by = User::id)]
fn users_named(name: &str) -> Vec<User>;

#[test]
fn a_query_reaches_the_base_and_the_global_joins_by_type() {
    let text = sql(&unreviewed_after(5));

    assert!(
        text.ends_with(concat!(
            r#"WHERE "t0"."reviewer" IS NULL AND "t0"."placed" > $1 AND "t1"."qty" > $2 "#,
            r#"ORDER BY "t0"."placed" DESC"#
        )),
        "{text}"
    );
    assert_eq!(
        sql(&users_named("Ada")),
        sql(&select::<User>()
            .filter(User::NAME.eq("Ada"))
            .order_by(User::ID.asc())
            .all())
    );
}

/// A user with a manager joined on a condition that walks into the
/// manager's own join, which comes after the manager's base.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User)]
pub struct ReachesAhead {
    name: String,
    #[inner_join(on = boss::manager::id == manager_id)]
    boss: Managed,
}

#[test]
fn a_join_condition_on_a_later_source_fails_before_it_runs() {
    let error = rupa_sql::render_query(&select::<ReachesAhead>().all(), &Postgres)
        .expect_err("a condition on a source joined later");

    assert!(
        error
            .to_string()
            .contains("refers to row source 2 the statement doesn't have"),
        "{error}"
    );
}

#[test]
fn a_field_pins_the_source_of_a_table_joined_twice() {
    let pinned = sql(&select::<Reports>().all());

    assert_eq!(
        pinned,
        concat!(
            r#"SELECT "t0"."name", "t1"."name" FROM "users" AS "t0" "#,
            r#"LEFT JOIN "users" AS "t1" ON "t1"."id" = "t0"."manager_id""#
        )
    );
    assert_eq!(pinned, sql(&select::<ReportsByAlias>().all()));
}
