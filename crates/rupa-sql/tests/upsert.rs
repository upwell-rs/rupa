//! Upsert rendering: one snapshot per dialect over the same cases, plus the
//! refusals that keep MySQL from guessing a conflict target.

use std::fmt::Write as _;

use rupa_core::builder::Assignment;
use rupa_core::column::{ColumnMeta, Generated, ScalarCodec, column_meta};
use rupa_core::ir::TableRef;
use rupa_core::prelude::*;
use rupa_core::{
    ConflictError, Dialect, Keyed, MySql, Postgres, ResultError, Row, Sqlite, UniqueKey, Value,
    excluded,
};
use rupa_sql::{RenderError, render_cached, render_query};

/// A setting: an identity id and a unique `(stack, key)`.
#[derive(Debug, Clone, PartialEq)]
struct Setting {
    id: i64,
    stack: String,
    key: String,
    value: String,
    hits: i64,
}

impl Setting {
    const ID: Column<Setting, i64, Scalar> = Column::scalar_in(<Setting as Relation>::TABLE, "id");
    const STACK: Column<Setting, String, Scalar> =
        Column::scalar_in(<Setting as Relation>::TABLE, "stack");
    const KEY: Column<Setting, String, Scalar> =
        Column::scalar_in(<Setting as Relation>::TABLE, "key");
    const VALUE: Column<Setting, String, Scalar> =
        Column::scalar_in(<Setting as Relation>::TABLE, "value");
    const HITS: Column<Setting, i64, Scalar> =
        Column::scalar_in(<Setting as Relation>::TABLE, "hits");
}

impl FromRow for Setting {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Setting {
            id: Self::ID.read(row, 0)?,
            stack: Self::STACK.read(row, 1)?,
            key: Self::KEY.read(row, 2)?,
            value: Self::VALUE.read(row, 3)?,
            hits: Self::HITS.read(row, 4)?,
        })
    }
}

impl Relation for Setting {
    const TABLE: TableRef = TableRef::with_schema("app", "settings");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id")
            .primary_key()
            .generated(Generated::Identity),
        column_meta::<String, ScalarCodec<String>>("stack", "stack"),
        column_meta::<String, ScalarCodec<String>>("key", "key"),
        column_meta::<String, ScalarCodec<String>>("value", "value"),
        column_meta::<i64, ScalarCodec<i64>>("hits", "hits"),
    ];
    const UNIQUE_KEYS: Option<&'static [UniqueKey]> =
        Some(&[UniqueKey::named("settings_stack_key", &["stack", "key"])]);
}

impl Entity for Setting {
    type Id = i64;

    fn id(&self) -> &i64 {
        &self.id
    }

    fn to_values(&self) -> Vec<Value> {
        vec![
            Self::ID.encode(&self.id),
            Self::STACK.encode(&self.stack),
            Self::KEY.encode(&self.key),
            Self::VALUE.encode(&self.value),
            Self::HITS.encode(&self.hits),
        ]
    }
}

impl Updatable<Setting> for Setting {
    type Key = Keyed<i64>;

    fn key(&self) -> Keyed<i64> {
        Keyed(self.id)
    }

    fn update_values(&self) -> Vec<(&'static str, Value)> {
        Setting::COLUMNS
            .iter()
            .map(|c| c.name)
            .zip(self.to_values())
            .skip(1)
            .collect()
    }
}

/// A setting to write: everything but the generated id.
struct NewSetting {
    stack: &'static str,
    key: &'static str,
    value: &'static str,
}

impl Insertable<Setting> for NewSetting {
    fn insert_values(&self) -> Vec<(&'static str, Value)> {
        vec![
            ("stack", Value::Text(self.stack.into())),
            ("key", Value::Text(self.key.into())),
            ("value", Value::Text(self.value.into())),
            ("hits", Value::I64(1)),
        ]
    }
}

/// The same relation without a unique-key declaration.
struct Undeclared;

impl FromRow for Undeclared {
    fn from_row(_row: &dyn Row) -> Result<Self, ResultError> {
        Ok(Undeclared)
    }
}

impl Relation for Undeclared {
    const TABLE: TableRef = Setting::TABLE;
    const ID_COLUMNS: &'static [&'static str] = Setting::ID_COLUMNS;
    const COLUMNS: &'static [ColumnMeta] = Setting::COLUMNS;
}

impl Insertable<Undeclared> for NewSetting {
    fn insert_values(&self) -> Vec<(&'static str, Value)> {
        <Self as Insertable<Setting>>::insert_values(self)
    }
}

const ROW: NewSetting = NewSetting {
    stack: "prod",
    key: "theme",
    value: "dark",
};

fn show<R>(q: &Query<R>, d: &dyn Dialect) -> String {
    match render_query(q, d) {
        Ok(r) => {
            let mut out = r.sql;
            for (i, p) in r.params.iter().enumerate() {
                let _ = write!(out, "\n  {} = {p:?}", i + 1);
            }

            out
        }
        Err(e) => format!("error: {e:?}"),
    }
}

fn counter() -> Assignment<Setting> {
    Setting::HITS.to(Expr::<i64>::raw_op(
        "+",
        Expr::<i64>::from_node(Setting::HITS.into_node()),
        excluded(Setting::HITS),
    ))
}

fn cases(d: &dyn Dialect) -> String {
    let all: Vec<(&str, String)> = vec![
        (
            "do nothing",
            show(
                &insert::<Setting>()
                    .value(&ROW)
                    .on_conflict((Setting::STACK, Setting::KEY))
                    .do_nothing()
                    .affected(),
                d,
            ),
        ),
        (
            "do update: the proposed values",
            show(
                &insert::<Setting>()
                    .value(&ROW)
                    .on_conflict((Setting::STACK, Setting::KEY))
                    .do_update(Setting::VALUE)
                    .affected(),
                d,
            ),
        ),
        (
            "do update set: existing row, excluded and a bound value",
            show(
                &insert::<Setting>()
                    .value(&ROW)
                    .on_conflict((Setting::STACK, Setting::KEY))
                    .do_update_set([Setting::VALUE.to("changed"), counter()])
                    .affected(),
                d,
            ),
        ),
        (
            "on constraint",
            show(
                &insert::<Setting>()
                    .value(&ROW)
                    .on_constraint("settings_stack_key")
                    .do_update(Setting::VALUE)
                    .affected(),
                d,
            ),
        ),
        (
            "outcome: do update",
            show(
                &insert::<Setting>()
                    .value(&ROW)
                    .on_conflict((Setting::STACK, Setting::KEY))
                    .do_update(Setting::VALUE)
                    .outcome(),
                d,
            ),
        ),
        (
            "outcome: do nothing",
            show(
                &insert::<Setting>()
                    .value(&ROW)
                    .on_conflict((Setting::STACK, Setting::KEY))
                    .do_nothing()
                    .outcome(),
                d,
            ),
        ),
        (
            "returning",
            show(
                &insert::<Setting>()
                    .value(&ROW)
                    .on_conflict((Setting::STACK, Setting::KEY))
                    .do_update(Setting::VALUE)
                    .returning_one(),
                d,
            ),
        ),
        (
            "several rows",
            show(
                &insert::<Setting>()
                    .values([&ROW, &ROW])
                    .on_conflict((Setting::STACK, Setting::KEY))
                    .do_update(Setting::VALUE)
                    .affected(),
                d,
            ),
        ),
        (
            "undeclared unique keys",
            show(
                &insert::<Undeclared>()
                    .value(&ROW)
                    .on_conflict(Setting::KEY_UNDECLARED)
                    .do_nothing()
                    .affected(),
                d,
            ),
        ),
    ];

    let mut out = String::new();
    for (name, sql) in all {
        let _ = writeln!(out, "-- {name}\n{sql}\n");
    }

    out
}

impl Setting {
    const KEY_UNDECLARED: Column<Undeclared, String, Scalar> =
        Column::scalar_in(<Undeclared as Relation>::TABLE, "key");
}

#[test]
fn postgres() {
    insta::assert_snapshot!(cases(&Postgres));
}

#[test]
fn mysql() {
    insta::assert_snapshot!(cases(&MySql));
}

#[test]
fn sqlite() {
    insta::assert_snapshot!(cases(&Sqlite));
}

#[test]
fn refusals_are_typed() {
    let partial = insert::<Setting>()
        .value(&ROW)
        .on_conflict(Setting::STACK)
        .do_nothing()
        .affected();
    let constraint = insert::<Setting>()
        .value(&ROW)
        .on_constraint("settings_stack_key")
        .do_nothing()
        .affected();
    let outcome_of_update = insert::<Setting>()
        .value(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update(Setting::VALUE)
        .outcome();
    let outcome_of_nothing = insert::<Setting>()
        .value(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_nothing()
        .outcome();
    let reordered = insert::<Setting>()
        .value(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update_set([
            Setting::VALUE.to("changed"),
            Setting::HITS.to(Expr::<i64>::raw_op(
                "+",
                Expr::<i64>::from_node(Setting::HITS.into_node()),
                Expr::<i64>::from_node(Setting::VALUE.into_node()),
            )),
        ])
        .affected();
    let outside = insert::<Setting>()
        .value(&NewSetting {
            stack: "a",
            key: "b",
            value: "c",
        })
        .returning_one();
    let excluded_unset = insert::<Setting>()
        .value(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update_set(Setting::HITS.to(excluded(Setting::ID)))
        .affected();

    assert_eq!(
        render_query(&partial, &MySql),
        Err(RenderError::Conflict(ConflictError::AmbiguousTarget {
            dialect: MySql.id()
        }))
    );
    assert!(render_query(&partial, &Postgres).is_ok());
    assert_eq!(
        render_query(&constraint, &Sqlite),
        Err(RenderError::Conflict(ConflictError::ConstraintTarget {
            dialect: Sqlite.id()
        }))
    );
    assert_eq!(
        render_query(&outcome_of_update, &Sqlite),
        Err(RenderError::Conflict(ConflictError::OutcomeUnknown {
            dialect: Sqlite.id()
        }))
    );
    assert!(render_query(&outcome_of_update, &Postgres).is_ok());
    assert!(render_query(&outcome_of_nothing, &Sqlite).is_ok());
    for outcome in [&outcome_of_update, &outcome_of_nothing] {
        assert_eq!(
            render_query(outcome, &MySql),
            Err(RenderError::Conflict(ConflictError::OutcomeUnknown {
                dialect: MySql.id()
            }))
        );
    }
    assert_eq!(
        render_query(&reordered, &MySql),
        Err(RenderError::Conflict(ConflictError::AssignmentOrder {
            column: "value"
        }))
    );
    assert!(render_query(&reordered, &Postgres).is_ok());
    assert!(render_query(&outside, &Postgres).is_ok());
    assert_eq!(
        render_query(&excluded_unset, &Postgres),
        Err(RenderError::Conflict(ConflictError::NotInserted {
            column: "id"
        }))
    );
}

#[test]
fn excluded_outside_an_upsert_is_refused() {
    let q = update::<Setting>()
        .set_expr(Setting::VALUE, excluded(Setting::VALUE))
        .filter(Setting::ID.eq(1))
        .build::<u64>();

    assert_eq!(
        render_query(&q, &Postgres),
        Err(RenderError::Conflict(
            ConflictError::ExcludedOutsideUpsert { column: "value" }
        ))
    );
}

#[test]
fn the_conflict_clause_is_part_of_the_cache_key() {
    let base = || insert::<Setting>().value(&ROW);
    let queries = [
        base().build::<u64>().into_statement(),
        base()
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_nothing()
            .affected()
            .into_statement(),
        base()
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_update(Setting::VALUE)
            .affected()
            .into_statement(),
        base()
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_update(Setting::HITS)
            .affected()
            .into_statement(),
        base()
            .on_constraint("settings_stack_key")
            .do_update(Setting::VALUE)
            .affected()
            .into_statement(),
        base()
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_update(Setting::VALUE)
            .outcome()
            .into_statement(),
    ];

    let rendered: Vec<String> = queries
        .iter()
        .map(|s| {
            render_cached(s, &Postgres)
                .expect("every case renders on PostgreSQL")
                .sql
                .to_string()
        })
        .collect();

    for (n, sql) in rendered.iter().enumerate() {
        assert!(
            !rendered[..n].contains(sql),
            "case {n} reused another case's SQL: {sql}"
        );
    }
}
