//! Write shapes and filters over borrowed fields: `&'a T`, `Cow<'a, T>`,
//! `Option<&'a T>`. Each has its column kind and writes the same values as
//! the owned field, lent instead of copied. With `from`, a shape converts
//! from its entity: borrowed from `&'a User`, or moved from a `User`.

use std::borrow::Cow;

use rupa::Filter;
use rupa::core::ir::ExprNode;
use rupa::core::{SqlType, Value, ValueRef};
use rupa::prelude::*;
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
struct Prefs {
    theme: String,
}

/// A user that write shapes borrow from.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "users", insert, update)]
struct User {
    #[id]
    id: i64,
    email: String,
    nickname: Option<String>,
    avatar: Vec<u8>,
    #[column(json)]
    prefs: Prefs,
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "handles", insert)]
struct Handle {
    #[id]
    name: String,
    title: String,
}

/// Every field borrowed: a reference, a `Cow`, an optional reference.
#[derive(Insertable)]
#[insertable(entity = User, from)]
struct NewUser<'a> {
    id: &'a i64,
    email: &'a str,
    nickname: Option<&'a str>,
    avatar: Cow<'a, [u8]>,
    prefs: &'a Prefs,
}

/// A patch borrowing what it sets, with a nullable column it may clear.
#[derive(Updatable)]
#[updatable(entity = User, from)]
struct Rename<'a> {
    #[id]
    id: i64,
    email: Option<Cow<'a, str>>,
    nickname: Option<Option<&'a str>>,
}

/// A patch keyed by a borrowed text id.
#[derive(Updatable)]
#[updatable(entity = Handle)]
struct Retitle<'a> {
    #[id]
    name: &'a str,
    title: Option<&'a str>,
}

/// An owned shape, moved out of an owned entity.
#[derive(Debug, PartialEq, Insertable)]
#[insertable(entity = Handle, from)]
struct NewHandle {
    name: String,
    title: String,
}

/// A filter comparing borrowed text, required and optional.
#[derive(Filter)]
#[filter(entity = User)]
struct ByEmail<'a> {
    #[filter(eq = email)]
    email: &'a str,
    #[filter(eq = nickname)]
    nickname: Option<Cow<'a, str>>,
}

fn user() -> User {
    User {
        id: 7,
        email: "ada@example.com".into(),
        nickname: None,
        avatar: vec![1, 2, 3],
        prefs: Prefs {
            theme: "dark".into(),
        },
    }
}

#[test]
fn a_borrowed_insert_shape_writes_the_entitys_values_lent() {
    let user = user();
    let shape = NewUser {
        id: &user.id,
        email: &user.email,
        nickname: user.nickname.as_deref(),
        avatar: Cow::Borrowed(&user.avatar),
        prefs: &user.prefs,
    };

    let lent: Vec<_> = shape.insert_values().collect();
    let whole: Vec<Value> = user.insert_values().map(ValueRef::into_value).collect();

    assert_eq!(
        <NewUser<'_> as Insertable<User>>::INSERT_COLUMNS,
        <User as Insertable<User>>::INSERT_COLUMNS
    );
    assert!(matches!(lent[1], ValueRef::Text(text) if std::ptr::eq(text, user.email.as_str())));
    assert!(
        matches!(lent[3], ValueRef::Bytes(bytes) if std::ptr::eq(bytes, user.avatar.as_slice()))
    );
    assert_eq!(lent[2], ValueRef::Null(SqlType::Text));
    assert_eq!(
        lent.into_iter()
            .map(ValueRef::into_value)
            .collect::<Vec<_>>(),
        whole
    );
}

#[test]
fn a_borrowed_patch_sets_and_clears_what_it_lends() {
    let email = String::from("grace@example.com");
    let patch = Rename {
        id: 7,
        email: Some(Cow::Borrowed(&email)),
        nickname: Some(None),
    };
    let unchanged = Rename {
        id: 7,
        email: None,
        nickname: None,
    };

    let values: Vec<_> = patch.update_values().collect();
    let key = rupa::__macro_support::shape_key::<User, _>(&patch).expect("its own id type");

    assert_eq!(
        <Rename<'_> as Updatable<User>>::SET_COLUMNS,
        ["email", "nickname"]
    );
    assert!(matches!(values[0], Some(ValueRef::Text(text)) if std::ptr::eq(text, email.as_str())));
    assert_eq!(values[1], Some(ValueRef::Null(SqlType::Text)));
    assert_eq!(key.as_slice(), [ValueRef::I64(7)]);
    assert!(unchanged.update_values().all(|v| v.is_none()));
}

#[test]
fn a_patch_keyed_by_borrowed_text_lends_its_key() {
    let name = String::from("main");
    let patch = Retitle {
        name: &name,
        title: Some("Main"),
    };

    let key = rupa::__macro_support::shape_key::<Handle, _>(&patch).expect("text for a String id");

    assert!(matches!(key.as_slice(), [ValueRef::Text(text)] if std::ptr::eq(*text, name.as_str())));
    assert_eq!(
        patch.update_values().collect::<Vec<_>>(),
        [Some(ValueRef::Text("Main"))]
    );
}

#[test]
fn a_borrowed_filter_compares_like_owned_text() {
    let filter = ByEmail {
        email: "ada@example.com",
        nickname: Some(Cow::Owned("ada".into())),
    };
    let without = ByEmail {
        email: "ada@example.com",
        nickname: None,
    };

    let expected: ExprNode = User::EMAIL
        .eq("ada@example.com")
        .and(User::NICKNAME.eq("ada"))
        .into_node();

    assert_eq!(filter.condition().into_node(), expected);
    assert_eq!(
        without.condition().into_node(),
        User::EMAIL.eq("ada@example.com").into_node()
    );
}

#[test]
fn a_from_shape_borrows_its_entity_or_takes_it() {
    let user = User {
        nickname: Some("ada".into()),
        ..user()
    };

    let shape = NewUser::from(&user);
    let patch = Rename::from(&user);
    let handle = NewHandle::from(Handle {
        name: "main".into(),
        title: "Main".into(),
    });

    assert!(std::ptr::eq(shape.email, user.email.as_str()));
    assert_eq!(
        shape.insert_values().collect::<Vec<_>>(),
        user.insert_values().collect::<Vec<_>>()
    );
    assert_eq!(patch.id, 7);
    assert!(
        matches!(patch.email, Some(Cow::Borrowed(email)) if std::ptr::eq(email, user.email.as_str()))
    );
    assert_eq!(patch.nickname, Some(Some("ada")));
    assert_eq!(
        handle,
        NewHandle {
            name: "main".into(),
            title: "Main".into(),
        }
    );
}
