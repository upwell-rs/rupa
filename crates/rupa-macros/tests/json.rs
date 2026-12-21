//! JSON fields in each of their forms, `Json<T>`, `#[column(json)]` and an
//! `Option` of both: the columns they make, the values they write and what
//! those columns take.

use rupa::core::StorageKind;
use rupa::core::schema::{ColumnDef, ColumnType};
use rupa::core::{SqlType, Value, ValueRef};
use rupa::prelude::*;
use rupa::{Json, JsonKind, count};
use rupa_driver_memory::MemoryDb;
use serde::{Deserialize, Serialize};

/// A document with no `ScalarColumn` impl.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Prefs {
    theme: String,
}

/// An `Option` the macro cannot see.
type Maybe<T> = Option<T>;

/// A name the macro cannot recognise as `Json`.
type Document = Json<Prefs>;

/// One column per form of a JSON field.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "accounts", insert, update_columns)]
struct Account {
    #[id]
    id: i64,
    wrapped: Json<Prefs>,
    #[column(json)]
    marked: Prefs,
    wrapped_nullable: Option<Json<Prefs>>,
    #[column(json)]
    marked_nullable: Option<Prefs>,
    aliased: Document,
    aliased_nullable: Maybe<Json<Prefs>>,
    #[column(json)]
    marked_aliased_nullable: Maybe<Prefs>,
}

/// Accounts by which of their nullable documents are absent.
#[derive(Debug, Default, Filter)]
#[filter(entity = Account)]
struct Absent {
    #[filter(is_null = wrapped)]
    wrapped: Option<bool>,
    #[filter(is_null = marked)]
    marked: Option<bool>,
    #[filter(is_null = wrapped_nullable)]
    wrapped_nullable: Option<bool>,
    #[filter(is_null = marked_nullable)]
    marked_nullable: Option<bool>,
}

fn prefs(theme: &str) -> Prefs {
    Prefs {
        theme: theme.into(),
    }
}

/// An account whose documents all hold `theme`, the nullable ones only if
/// `nullable`.
fn account(id: i64, theme: &str, nullable: bool) -> Account {
    let present = nullable.then(|| prefs(theme));

    Account {
        id,
        wrapped: Json(prefs(theme)),
        marked: prefs(theme),
        wrapped_nullable: present.clone().map(Json),
        marked_nullable: present.clone(),
        aliased: Json(prefs(theme)),
        aliased_nullable: present.clone().map(Json),
        marked_aliased_nullable: present,
    }
}

/// Account 1 without its nullable documents and account 2 with them.
fn seeded() -> (MemoryDb, [Account; 2]) {
    let accounts = [account(1, "dark", false), account(2, "light", true)];
    let mut db = MemoryDb::new();

    db.register::<Account>();
    insert::<Account>()
        .values(&accounts)
        .affected()
        .execute(&db)
        .expect("accounts insert");

    (db, accounts)
}

fn ids(db: &MemoryDb, condition: Expr<bool, Account>) -> Vec<i64> {
    select::<Account>()
        .filter(condition)
        .order_by(Account::ID.asc())
        .column(Account::ID)
        .execute(db)
        .expect("accounts are filtered")
}

#[test]
fn every_form_makes_a_json_column() {
    let _: Column<Account, Json<Prefs>, JsonKind> = Account::WRAPPED;
    let _: Column<Account, Prefs, JsonKind> = Account::MARKED;
    let _: Column<Account, Option<Json<Prefs>>, JsonKind> = Account::WRAPPED_NULLABLE;
    let _: Column<Account, Option<Prefs>, JsonKind> = Account::MARKED_NULLABLE;
    let _: Column<Account, Json<Prefs>, JsonKind> = Account::ALIASED;
    let _: Column<Account, Option<Json<Prefs>>, JsonKind> = Account::ALIASED_NULLABLE;
    let _: Column<Account, Option<Prefs>, JsonKind> = Account::MARKED_ALIASED_NULLABLE;
    let nullable = |name| ColumnDef::new(name, ColumnType::Json).nullable();
    let columns: Vec<_> = Account::COLUMNS[1..]
        .iter()
        .map(ColumnDef::from_meta)
        .collect();

    assert!(
        Account::COLUMNS[1..]
            .iter()
            .all(|column| column.kind == StorageKind::Json)
    );
    assert_eq!(
        columns,
        [
            ColumnDef::new("wrapped", ColumnType::Json),
            ColumnDef::new("marked", ColumnType::Json),
            nullable("wrapped_nullable"),
            nullable("marked_nullable"),
            ColumnDef::new("aliased", ColumnType::Json),
            nullable("aliased_nullable"),
            nullable("marked_aliased_nullable"),
        ]
    );
}

#[test]
fn every_form_stores_the_same_value_and_reads_back() {
    let (db, accounts) = seeded();
    let written = |account: &Account| -> Vec<Value> {
        account
            .insert_values()
            .skip(1)
            .map(ValueRef::into_value)
            .collect()
    };
    let dark = || Value::Json(serde_json::json!({ "theme": "dark" }));
    let light = || Value::Json(serde_json::json!({ "theme": "light" }));
    let null = || Value::Null(SqlType::Json);

    assert_eq!(
        written(&accounts[0]),
        [dark(), dark(), null(), null(), dark(), null(), null()]
    );
    assert_eq!(written(&accounts[1]), [(); 7].map(|()| light()));

    let read = select::<Account>()
        .order_by(Account::ID.asc())
        .all()
        .execute(&db)
        .expect("accounts decode");

    assert_eq!(read, accounts);
}

#[test]
fn every_form_takes_json_paths_and_null_tests() {
    let (db, _) = seeded();

    macro_rules! check {
        ($($column:ident => $dark:expr, $null:expr;)+) => {$(
            let dark = Account::$column.path("theme").text().eq("dark");

            assert_eq!(ids(&db, dark), $dark, stringify!($column));
            assert_eq!(ids(&db, Account::$column.is_null()), $null, stringify!($column));
        )+};
    }

    check! {
        WRAPPED => [1], [0; 0];
        MARKED => [1], [0; 0];
        WRAPPED_NULLABLE => [0; 0], [1];
        MARKED_NULLABLE => [0; 0], [1];
        ALIASED => [1], [0; 0];
        ALIASED_NULLABLE => [0; 0], [1];
        MARKED_ALIASED_NULLABLE => [0; 0], [1];
    }
}

#[test]
fn a_filter_tests_every_form_for_null() {
    let (db, _) = seeded();
    let found = |filter: Absent| ids(&db, filter.condition());
    let some = Some(true);

    assert_eq!(
        found(Absent {
            wrapped: some,
            ..Absent::default()
        }),
        [0; 0]
    );
    assert_eq!(
        found(Absent {
            marked: some,
            ..Absent::default()
        }),
        [0; 0]
    );
    assert_eq!(
        found(Absent {
            wrapped_nullable: some,
            ..Absent::default()
        }),
        [1]
    );
    assert_eq!(
        found(Absent {
            marked_nullable: some,
            ..Absent::default()
        }),
        [1]
    );
    assert_eq!(
        found(Absent {
            wrapped_nullable: Some(false),
            marked_nullable: Some(false),
            ..Absent::default()
        }),
        [2]
    );
}

#[test]
fn a_wrapped_column_is_set_from_another_and_counted() {
    let (db, _) = seeded();

    assert_eq!(
        select::<Account>()
            .column(count(Account::WRAPPED_NULLABLE))
            .execute(&db)
            .expect("documents are counted"),
        [1]
    );

    update::<Account>()
        .set_expr(Account::WRAPPED_NULLABLE, Account::WRAPPED)
        .affected()
        .execute(&db)
        .expect("a document is copied");

    assert_eq!(ids(&db, Account::WRAPPED_NULLABLE.is_null()), [0; 0]);
    assert_eq!(
        ids(
            &db,
            Account::WRAPPED_NULLABLE.path("theme").text().eq("dark")
        ),
        [1]
    );
}
