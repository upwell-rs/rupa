//! JSON fields in each of their forms, `Json<T>`, `#[column(json)]` and an
//! `Option` of both: the columns they make, the values they write and what
//! those columns take.

use rupa::core::prepared::{Bind, Placeholder, StaticQuery};
use rupa::core::schema::{ColumnDef, ColumnType};
use rupa::core::{ExcludedJson, SqlType, StorageKind, Value, ValueRef};
use rupa::prelude::*;
use rupa::{Json, JsonKind, count, excluded};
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

/// Scalar types stored as documents, beside a text column.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "drafts", insert, update_columns)]
struct Draft {
    #[id]
    id: i64,
    name: String,
    #[column(json)]
    note: String,
    #[column(json)]
    old_note: Option<String>,
}

/// Whether an account holds its nullable documents.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Nullable {
    Absent,
    Present,
}

fn prefs(theme: &str) -> Prefs {
    Prefs {
        theme: theme.into(),
    }
}

/// An account whose documents all hold `theme`, the nullable ones only if
/// they are present.
fn account(id: i64, theme: &str, nullable: Nullable) -> Account {
    let present = (nullable == Nullable::Present).then(|| prefs(theme));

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
    let accounts = [
        account(1, "dark", Nullable::Absent),
        account(2, "light", Nullable::Present),
    ];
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
    let read = select::<Account>()
        .order_by(Account::ID.asc())
        .all()
        .execute(&db)
        .expect("accounts decode");

    assert_eq!(
        written(&accounts[0]),
        [dark(), dark(), null(), null(), dark(), null(), null()]
    );
    assert_eq!(written(&accounts[1]), [(); 7].map(|()| light()));
    assert_eq!(Account::WRAPPED.encode(&accounts[0].wrapped), dark());
    assert_eq!(Account::WRAPPED_NULLABLE.encode(&None), null());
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

    macro_rules! check {
        ($($($field:ident: $absent:literal),+ => $found:expr;)+) => {$(
            let filter = Absent {
                $($field: Some($absent),)+
                ..Absent::default()
            };

            assert_eq!(ids(&db, filter.condition()), $found, "{filter:?}");
        )+};
    }

    check! {
        wrapped: true => [0; 0];
        marked: true => [0; 0];
        wrapped_nullable: true => [1];
        marked_nullable: true => [1];
        wrapped_nullable: false, marked_nullable: false => [2];
    }
}

#[test]
fn every_form_is_counted_and_set_from_another_column() {
    macro_rules! check {
        ($($nullable:ident from $column:ident),+ $(,)?) => {$(
            let (db, _) = seeded();
            let dark = Account::$nullable.path("theme").text().eq("dark");
            let counted = || {
                select::<Account>()
                    .column(count(Account::$nullable))
                    .execute(&db)
                    .expect("documents are counted")
            };

            assert_eq!(counted(), [1], stringify!($nullable));

            update::<Account>()
                .set_expr(Account::$nullable, Account::$column)
                .affected()
                .execute(&db)
                .expect("a document is copied");

            assert_eq!(counted(), [2], stringify!($nullable));
            assert_eq!(ids(&db, dark), [1], stringify!($nullable));
        )+};
    }

    check! {
        WRAPPED_NULLABLE from WRAPPED,
        MARKED_NULLABLE from MARKED,
        ALIASED_NULLABLE from ALIASED,
        MARKED_ALIASED_NULLABLE from MARKED,
    }
}

#[test]
fn a_proposed_document_keeps_its_kind_and_type() {
    let _: ExcludedJson<Account, Prefs> = excluded(Account::MARKED);
    let _: ExcludedJson<Account, Option<Prefs>> = excluded(Account::MARKED_NULLABLE);
    let _: Expr<Json<Prefs>, Account> = excluded(Account::WRAPPED).into();
    let _: Expr<Option<Json<Prefs>>, Account> = excluded(Account::WRAPPED_NULLABLE).into();
    let _: Expr<i64, Account> = excluded(Account::ID);
}

/// A database holding one draft.
fn drafted() -> (MemoryDb, Draft) {
    let draft = Draft {
        id: 1,
        name: "name".into(),
        note: "first".into(),
        old_note: None,
    };
    let mut db = MemoryDb::new();

    db.register::<Draft>();
    insert::<Draft>()
        .value(&draft)
        .affected()
        .execute(&db)
        .expect("a draft inserts");

    (db, draft)
}

fn draft(db: &MemoryDb) -> Draft {
    select::<Draft>()
        .one()
        .execute(db)
        .expect("the draft decodes")
}

#[test]
fn a_marked_text_field_stores_every_expression_as_a_document() {
    let (db, mut expected) = drafted();

    macro_rules! check {
        ($($note:expr, $old_note:expr => $stored:literal, $old_stored:expr;)+) => {$(
            update::<Draft>()
                .set_expr(Draft::NOTE, $note)
                .set_expr(Draft::OLD_NOTE, $old_note)
                .affected()
                .execute(&db)
                .expect("a draft is updated");
            expected.note = $stored.into();
            expected.old_note = $old_stored.map(str::to_owned);

            assert_eq!(draft(&db), expected);
        )+};
    }

    check! {
        "value".to_owned(), "old".to_owned() => "value", Some("old");
        bind(Json("bound".to_owned())), bind(Json("old".to_owned())) => "bound", Some("old");
        Draft::OLD_NOTE, Draft::NOTE => "old", Some("bound");
        Draft::NOTE, None => "old", None::<&str>;
        Draft::NOTE, bind(Some(Json("some".to_owned()))) => "old", Some("some");
        Draft::NOTE, bind(None::<Json<String>>) => "old", None::<&str>;
        Draft::NOTE, bind(Json(None::<String>)) => "old", None::<&str>;
    }
}

#[test]
fn a_placeholder_stores_a_marked_text_field_as_a_document() {
    static RENAME: StaticQuery<u64> = StaticQuery::new(|| {
        update::<Draft>()
            .set_expr(Draft::NOTE, Placeholder::<&Json<String>>::new(0))
            .set_expr(Draft::OLD_NOTE, Placeholder::<Option<Json<String>>>::new(1))
            .affected()
    });

    let (db, mut expected) = drafted();
    let note = Json("slot".to_owned());

    for old_note in [Some(Json("old".to_owned())), None] {
        db.execute_bound(
            RENAME.bind(&[note.bind(), old_note.bind()]),
            RENAME.query().expect(),
        )
        .expect("a draft is updated");
        expected.note.clone_from(&note);
        expected.old_note = old_note.map(Json::into_inner);

        assert_eq!(draft(&db), expected);
    }
}

#[test]
fn an_upsert_overwrites_a_marked_text_field_with_the_proposed_document() {
    let (db, mut expected) = drafted();

    for old_note in [Some("old".to_owned()), None] {
        expected.note.push_str(" again");
        expected.old_note = old_note;
        insert::<Draft>()
            .value(&expected)
            .on_conflict(Draft::ID)
            .do_update_set([
                Draft::NAME.to(excluded(Draft::NAME)),
                Draft::NOTE.to(excluded(Draft::NOTE)),
                Draft::OLD_NOTE.to(excluded(Draft::OLD_NOTE)),
            ])
            .affected()
            .execute(&db)
            .expect("a draft is upserted");

        assert_eq!(draft(&db), expected);
    }
}
