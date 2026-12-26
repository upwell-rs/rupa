//! Upsert rendering: one snapshot per dialect over the same cases, plus the
//! refusals that keep MySQL from guessing a conflict target.

use std::fmt::Write as _;

use rupa_core::builder::Assignment;
use rupa_core::column::{ColumnMeta, Generated, ScalarCodec, column_meta};
use rupa_core::ir::{ExprNode, Statement, TableRef};
use rupa_core::prelude::*;
use rupa_core::{
    CanInsert, CanUpdateColumns, ConflictError, Dialect, MySql, Postgres, ResultError, Row, Sqlite,
    UniqueKey, Value, ValueRef, excluded,
};
use rupa_sql::{RenderError, render, render_cached, render_query};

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
    type IdRef<'a> = &'a i64;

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

impl CanInsert for Setting {}

impl CanUpdateColumns for Setting {}

/// A setting to write: everything but the generated id.
struct NewSetting {
    stack: &'static str,
    key: &'static str,
    value: &'static str,
}

impl Insertable<Setting> for NewSetting {
    const INSERT_COLUMNS: &'static [&'static str] = &["stack", "key", "value", "hits"];

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        [
            ValueRef::Text(self.stack),
            ValueRef::Text(self.key),
            ValueRef::Text(self.value),
            ValueRef::I64(1),
        ]
        .into_iter()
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

impl CanInsert for Undeclared {}

impl Insertable<Undeclared> for NewSetting {
    const INSERT_COLUMNS: &'static [&'static str] = <Self as Insertable<Setting>>::INSERT_COLUMNS;

    fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
        <Self as Insertable<Setting>>::insert_values(self)
    }
}

/// `Setting` stored in a table with another name, to show the name cannot
/// collide with what the upsert reads the rows through.
macro_rules! renamed {
    ($name:ident, $table:literal) => {
        struct $name(Setting);

        #[allow(dead_code, reason = "each renamed table uses only some handles")]
        impl $name {
            const KEY: Column<$name, String, Scalar> =
                Column::scalar_in(<$name as Relation>::TABLE, "key");
            const STACK: Column<$name, String, Scalar> =
                Column::scalar_in(<$name as Relation>::TABLE, "stack");
            const VALUE: Column<$name, String, Scalar> =
                Column::scalar_in(<$name as Relation>::TABLE, "value");
            const HITS: Column<$name, i64, Scalar> =
                Column::scalar_in(<$name as Relation>::TABLE, "hits");
        }

        impl FromRow for $name {
            fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
                Setting::from_row(row).map($name)
            }
        }

        impl Relation for $name {
            const TABLE: TableRef = TableRef::new($table);
            const ID_COLUMNS: &'static [&'static str] = Setting::ID_COLUMNS;
            const COLUMNS: &'static [ColumnMeta] = Setting::COLUMNS;
            const UNIQUE_KEYS: Option<&'static [UniqueKey]> = Setting::UNIQUE_KEYS;
        }

        impl Entity for $name {
            type Id = i64;
            type IdRef<'a> = &'a i64;

            fn id(&self) -> &i64 {
                self.0.id()
            }

            fn to_values(&self) -> Vec<Value> {
                self.0.to_values()
            }
        }

        impl CanInsert for $name {}

        impl CanUpdateColumns for $name {}

        impl Insertable<$name> for NewSetting {
            const INSERT_COLUMNS: &'static [&'static str] =
                <Self as Insertable<Setting>>::INSERT_COLUMNS;

            fn insert_values(&self) -> impl Iterator<Item = ValueRef<'_>> {
                <Self as Insertable<Setting>>::insert_values(self)
            }
        }
    };
}

renamed!(Excluded, "excluded");
renamed!(RupaExcluded, "rupa_excluded");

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
                    .values(&ROW)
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
                    .values(&ROW)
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
                    .values(&ROW)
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
                    .values(&ROW)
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
                    .values(&ROW)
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
                    .values(&ROW)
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
                    .values(&ROW)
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
                    .values(&ROW)
                    .on_conflict(Setting::KEY_UNDECLARED)
                    .do_nothing()
                    .affected(),
                d,
            ),
        ),
    ];

    let all = all.into_iter().chain([(
        "a table named excluded",
        show(
            &insert::<Excluded>()
                .values(&ROW)
                .on_conflict((Excluded::STACK, Excluded::KEY))
                .do_update_set(Excluded::HITS.to(Expr::<i64>::raw_op(
                    "+",
                    Expr::<i64>::from_node(Excluded::HITS.into_node()),
                    excluded(Excluded::HITS),
                )))
                .affected(),
            d,
        ),
    )]);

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
        .values(&ROW)
        .on_conflict(Setting::STACK)
        .do_nothing()
        .affected();
    let constraint = insert::<Setting>()
        .values(&ROW)
        .on_constraint("settings_stack_key")
        .do_nothing()
        .affected();
    let outcome_of_update = insert::<Setting>()
        .values(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update(Setting::VALUE)
        .outcome();
    let outcome_of_nothing = insert::<Setting>()
        .values(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_nothing()
        .outcome();
    let reordered = insert::<Setting>()
        .values(&ROW)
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
        .values(&NewSetting {
            stack: "a",
            key: "b",
            value: "c",
        })
        .returning_one();
    let excluded_unset = insert::<Setting>()
        .values(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update_set(Setting::HITS.to(excluded(Setting::ID)))
        .affected();

    let rendered = render_query(&partial, &MySql);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::AmbiguousTarget {
            dialect: MySql.id()
        }),
        "{rendered:?}"
    );
    assert!(render_query(&partial, &Postgres).is_ok());
    let rendered = render_query(&constraint, &Sqlite);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::ConstraintTarget {
            dialect: Sqlite.id()
        }),
        "{rendered:?}"
    );
    let rendered = render_query(&outcome_of_update, &Sqlite);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::OutcomeUnknown {
            dialect: Sqlite.id()
        }),
        "{rendered:?}"
    );
    assert!(render_query(&outcome_of_update, &Postgres).is_ok());
    assert!(render_query(&outcome_of_nothing, &Sqlite).is_ok());
    for outcome in [&outcome_of_update, &outcome_of_nothing] {
        let rendered = render_query(outcome, &MySql);
        assert!(
            matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::OutcomeUnknown {
                dialect: MySql.id()
            }),
            "{rendered:?}"
        );
    }
    let rendered = render_query(&reordered, &MySql);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::AssignmentOrder {
            column: "value"
        }),
        "{rendered:?}"
    );
    assert!(render_query(&reordered, &Postgres).is_ok());
    assert!(render_query(&outside, &Postgres).is_ok());
    let rendered = render_query(&excluded_unset, &Postgres);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::NotInserted {
            column: "id"
        }),
        "{rendered:?}"
    );
}

/// MySQL's assignment order and the inserted-column check both see through
/// a bounded cast.
#[test]
fn upsert_checks_see_through_a_bounded_cast() {
    let reordered = insert::<Setting>()
        .values(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update_set([
            Setting::VALUE.to("changed"),
            Setting::HITS.to(Expr::<i64, Setting>::call(
                "length",
                [Setting::VALUE.cast::<rupa_core::VarChar<8>>()],
            )),
        ])
        .affected();

    let rendered = render_query(&reordered, &MySql);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::AssignmentOrder {
            column: "value"
        }),
        "{rendered:?}"
    );
    assert!(render_query(&reordered, &Postgres).is_ok());
}

/// `bool` reads as "written"; MySQL counts a skipped row 1, so it cannot
/// tell for `do_nothing` and refuses it. A count stays raw.
#[test]
fn a_bool_of_do_nothing_is_refused_on_mysql() {
    let nothing = || {
        insert::<Setting>()
            .values(&ROW)
            .on_conflict((Setting::STACK, Setting::KEY))
            .do_nothing()
    };
    let written = nothing().build::<bool>();
    let update = insert::<Setting>()
        .values(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update(Setting::VALUE)
        .build::<bool>();

    let rendered = render_query(&written, &MySql);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::OutcomeUnknown {
            dialect: MySql.id()
        }),
        "{rendered:?}"
    );
    assert!(render_query(&nothing().affected(), &MySql).is_ok());
    assert!(
        render_query(&update, &MySql).is_ok(),
        "an update always writes"
    );
    for d in [&Postgres as &dyn Dialect, &Sqlite] {
        assert!(render_query(&written, d).is_ok());
    }
}

/// MySQL reads the proposed row through `rupa_excluded`, so a table of that
/// name would make its columns ambiguous.
#[test]
fn mysql_refuses_a_table_named_like_its_row_alias() {
    let q = insert::<RupaExcluded>()
        .values(&ROW)
        .on_conflict((RupaExcluded::STACK, RupaExcluded::KEY))
        .do_update(RupaExcluded::VALUE)
        .affected();

    let rendered = render_query(&q, &MySql);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::ReservedTable {
            dialect: MySql.id(),
            table: "rupa_excluded",
        }),
        "{rendered:?}"
    );
    assert!(render_query(&q, &Postgres).is_ok());
}

#[test]
fn excluded_outside_an_upsert_is_refused() {
    let q = update::<Setting>()
        .set_expr(Setting::VALUE, excluded(Setting::VALUE))
        .filter(Setting::ID.eq(1))
        .build::<u64>();

    let rendered = render_query(&q, &Postgres);
    assert!(
        matches!(&rendered, Err(RenderError::Conflict(e)) if *e == ConflictError::ExcludedOutsideUpsert { column: "value" }),
        "{rendered:?}"
    );
}

#[test]
fn the_conflict_clause_is_part_of_the_cache_key() {
    let base = || insert::<Setting>().values(&ROW);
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

/// The builder's proof that the target is the only unique key holds for the
/// insert it was built for. Moved onto another table's insert, or kept
/// after the insert sets another key column (here the identity primary
/// key), it proves nothing, and MySQL refuses the clause as it would an
/// unproven one. The other dialects need no proof.
#[test]
fn a_sole_key_proof_is_bound_to_its_insert() {
    let Statement::Insert(built) = insert::<Setting>()
        .values(&ROW)
        .on_conflict((Setting::STACK, Setting::KEY))
        .do_update(Setting::VALUE)
        .affected()
        .into_statement()
    else {
        panic!("an upsert is an insert");
    };
    let refused = ConflictError::AmbiguousTarget {
        dialect: MySql.id(),
    };
    let mut with_id = built.clone();
    let mut moved = built.clone();

    with_id.columns.insert(0, "id");
    with_id.rows[0].insert(0, ExprNode::Value(Value::I64(7)));
    moved.table = TableRef::new("other_settings");

    assert!(
        render(&Statement::Insert(built), &MySql).is_ok(),
        "the builder's own insert"
    );

    for altered in [with_id, moved] {
        let statement = Statement::Insert(altered);

        for rendered in [
            render(&statement, &MySql).map(drop),
            render_cached(&statement, &MySql).map(drop),
        ] {
            assert!(
                matches!(&rendered, Err(RenderError::Conflict(e)) if *e == refused),
                "{rendered:?}"
            );
        }
        assert!(render(&statement, &Postgres).is_ok());
    }
}
