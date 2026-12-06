//! Write shapes and filters with type parameters: each generic field is
//! bounded to match the entity field of its name, so one declaration
//! writes owned, borrowed or `Cow` values. A repository takes a shape at
//! a concrete type, built once like any other.

use std::borrow::Cow;

use rupa::Filter;
use rupa::core::ir::ExprNode;
use rupa::core::{Value, ValueRef};

use super::*;

/// An account, written whole or through the shapes below.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "accounts", get, insert, update_columns, delete)]
pub struct Account {
    #[id]
    id: i64,
    email: String,
    nickname: Option<String>,
    score: i32,
}

/// The owner of accounts, for a filter reading a joined entity.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "owners")]
pub struct Owner {
    #[id]
    id: i64,
    name: String,
}

/// An insert shape whose email is any type an email can be written from.
#[derive(Insertable)]
#[insertable(entity = Account)]
pub struct Open<E> {
    id: i64,
    email: E,
    score: i32,
}

/// The same shape converted from an account it borrows.
#[derive(Debug, PartialEq, Insertable)]
#[insertable(entity = Account, from)]
pub struct Lent<'a, E> {
    id: i64,
    email: E,
    nickname: Option<&'a str>,
    score: i32,
}

/// The same shape moved out of an owned account.
#[derive(Debug, PartialEq, Insertable)]
#[insertable(entity = Account, from)]
pub struct Moved<E> {
    id: i64,
    email: E,
    score: i32,
}

/// A patch generic in its key and in what it sets.
#[derive(Updatable)]
#[updatable(entity = Account)]
pub struct Patch<K, E> {
    #[id]
    id: K,
    email: Option<E>,
    nickname: Option<Option<E>>,
}

/// A filter comparing, matching and listing values of any fitting type.
#[derive(Default, Filter)]
#[filter(entity = Account)]
pub struct Search<E, S> {
    #[filter(eq = email)]
    email: Option<E>,
    #[filter(like = email)]
    pattern: Option<E>,
    #[filter(gte = score)]
    min: Option<S>,
    #[filter(is_in = score)]
    scores: Option<Vec<S>>,
}

/// A join filter over the owner's name, generic like a plain one.
#[derive(Filter)]
#[filter(entity = Account)]
pub struct OwnedBy<N> {
    #[filter(eq = Owner::name)]
    name: N,
}

#[repository]
pub trait Accounts {
    #[query(get)]
    fn find(&self, id: i64) -> Result<Option<Account>, rupa::DatabaseError>;

    #[query(insert)]
    fn open(&self, account: &Open<&str>) -> Result<u64, rupa::DatabaseError>;

    #[query(insert)]
    fn open_owned(&self, account: &Open<String>) -> Result<u64, rupa::DatabaseError>;

    #[query(update)]
    fn patch(&self, patch: &Patch<i64, &str>) -> Result<u64, rupa::DatabaseError>;
}

fn account(id: i64, email: &str, nickname: Option<&str>, score: i32) -> Account {
    Account {
        id,
        email: email.into(),
        nickname: nickname.map(Into::into),
        score,
    }
}

fn values<V: Insertable<Account>>(shape: &V) -> Vec<Value> {
    shape.insert_values().map(ValueRef::into_value).collect()
}

#[test]
fn one_generic_shape_writes_owned_borrowed_and_cow_values_alike() {
    let email = String::from("ada@x");

    let owned = values(&Open {
        id: 1,
        email: email.clone(),
        score: 3,
    });
    let borrowed = Open {
        id: 1,
        email: email.as_str(),
        score: 3,
    };
    let cow = values(&Open {
        id: 1,
        email: Cow::Borrowed(email.as_str()),
        score: 3,
    });

    let lent: Vec<_> = borrowed.insert_values().collect();

    assert_eq!(
        <Open<&str> as Insertable<Account>>::INSERT_COLUMNS,
        ["id", "email", "score"]
    );
    assert!(matches!(lent[1], ValueRef::Text(text) if std::ptr::eq(text, email.as_str())));
    assert_eq!(
        owned,
        [Value::I64(1), Value::Text(email.clone()), Value::I32(3)]
    );
    assert_eq!(cow, owned);
}

#[test]
fn a_generic_from_shape_borrows_or_moves_its_entity() {
    let ada = account(1, "ada@x", Some("ada"), 3);

    let lent = Lent::<&str>::from(&ada);
    let cow = Lent::<Cow<'_, str>>::from(&ada);
    let moved = Moved::<String>::from(ada.clone());

    assert_eq!(
        lent,
        Lent {
            id: 1,
            email: "ada@x",
            nickname: Some("ada"),
            score: 3,
        }
    );
    assert_eq!(cow.email, Cow::Borrowed("ada@x"));
    assert_eq!(
        moved,
        Moved {
            id: 1,
            email: String::from("ada@x"),
            score: 3,
        }
    );
}

#[test]
fn a_generic_patch_sets_clears_and_keys_by_its_own_types() {
    let patch = Patch {
        id: 1_i64,
        email: Some("ada@y"),
        nickname: Some(None),
    };

    let key = rupa::__macro_support::shape_key::<Account, _>(&patch).expect("an i64 key");

    assert_eq!(
        <Patch<i64, &str> as Updatable<Account>>::SET_COLUMNS,
        ["email", "nickname"]
    );
    assert_eq!(key.as_slice(), [ValueRef::I64(1)]);
    assert_eq!(
        patch
            .update_values()
            .map(|v| v.map(ValueRef::into_value))
            .collect::<Vec<_>>(),
        [
            Some(Value::Text("ada@y".into())),
            Some(Value::Null(rupa::core::SqlType::Text))
        ]
    );
}

#[test]
fn a_generic_filter_compares_matches_and_lists_its_values() {
    let borrowed = Search {
        email: Some("ada@x"),
        pattern: Some("%@x"),
        min: Some(2_i32),
        scores: Some(vec![2, 3]),
    };
    let owned: Search<String, i32> = Search {
        email: Some("ada@x".into()),
        ..Search::default()
    };

    let expected: ExprNode = Account::EMAIL
        .eq("ada@x")
        .and(Account::EMAIL.like("%@x"))
        .and(Account::SCORE.ge(2))
        .and(Account::SCORE.in_([2, 3]))
        .into_node();

    assert_eq!(borrowed.condition().into_node(), expected);
    assert_eq!(
        owned.condition().into_node(),
        Account::EMAIL.eq("ada@x").into_node()
    );
}

#[test]
fn a_generic_join_filter_reads_the_joined_entity() {
    let rows = select::<Account>()
        .inner_join_on::<Owner>(|(a, o)| o.col(Owner::ID).eq(a.col(Account::ID)))
        .filter_by(&OwnedBy { name: "ada" })
        .all();

    let rendered = rupa::sql::render_query(&rows, &rupa::Postgres).expect("renders");

    assert!(rendered.sql.ends_with(".\"name\" = $1"), "{}", rendered.sql);
    assert_eq!(rendered.params, [Value::Text("ada".into())]);
}

#[test]
fn a_repository_writes_generic_shapes_at_their_concrete_types() {
    let mut db = MemoryDb::new();

    db.register::<Account>();

    let repo = AccountsRepo::new(&db);
    let opened = repo
        .open(&Open {
            id: 1,
            email: "ada@x",
            score: 3,
        })
        .expect("insert runs");
    let owned = repo
        .open_owned(&Open {
            id: 2,
            email: String::from("bob@x"),
            score: 4,
        })
        .expect("insert runs");
    let patched = repo
        .patch(&Patch {
            id: 1,
            email: Some("ada@y"),
            nickname: Some(Some("ada")),
        })
        .expect("update runs");

    assert_eq!((opened, owned, patched), (1, 1, 1));
    assert_eq!(
        repo.find(1).expect("get runs"),
        Some(account(1, "ada@y", Some("ada"), 3))
    );
    assert_eq!(
        repo.find(2).expect("get runs"),
        Some(account(2, "bob@x", None, 4))
    );
}

#[test]
fn a_repository_builds_each_concrete_shape_once() {
    let statics = <dyn Accounts>::__rupa_statics();
    let methods = statics
        .iter()
        .map(|(method, _)| *method)
        .collect::<Vec<_>>();

    assert_eq!(methods, ["find", "open", "open_owned", "patch"]);
}

#[test]
fn verify_renders_the_generic_shapes_for_every_dialect() {
    rupa::verify!(Accounts);
}
