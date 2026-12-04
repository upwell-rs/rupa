//! By-id methods that take borrowed keys: `&str` for text ids, `&[u8]` for
//! byte ids, through the facade and through `rupa-core` directly.

use rupa::ExecError;
use rupa::core::ResultError;
use rupa::{BytesTooLong, KeyError, TooLong, VarBinary, VarChar};

use super::*;

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "stacks", get, insert, delete)]
pub struct Stack {
    #[id]
    name: String,
    title: String,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "blobs", get, insert, delete)]
pub struct Blob {
    #[id]
    digest: VarBinary<4>,
    size: i32,
}

/// Direct use of `rupa-core`, with no facade in the generated paths.
#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[rupa(crate = rupa::core)]
#[entity(table = "handles", get, insert, delete)]
pub struct Handle {
    #[id]
    name: VarChar<8>,
    owner: i64,
}

#[repository]
pub trait Stacks {
    #[query(get)]
    fn by_name(&self, name: &str) -> Result<Option<Stack>, rupa::DatabaseError>;

    #[query(get)]
    fn by_owned_name(&self, name: String) -> Result<Option<Stack>, rupa::DatabaseError>;

    #[query(delete, entity = Stack)]
    fn remove(&self, name: &str) -> Result<bool, rupa::DatabaseError>;

    #[query(get)]
    fn blob(&self, digest: &[u8]) -> Result<Option<Blob>, rupa::DatabaseError>;

    #[query(delete, entity = Blob)]
    fn remove_blob(&self, digest: &[u8]) -> Result<u64, rupa::DatabaseError>;

    #[query(get)]
    fn handle(&self, name: &str) -> Result<Option<Handle>, rupa::DatabaseError>;
}

/// The same lookups as a dyn-compatible async repository.
#[repository]
pub trait AsyncStacks: Send + Sync {
    #[query(get)]
    async fn by_name(&self, name: &str) -> Result<Option<Stack>, rupa::DatabaseError>;

    #[query(delete, entity = Stack)]
    async fn remove(&self, name: &str) -> Result<bool, rupa::DatabaseError>;
}

fn key_db() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Stack>()
        .register::<Blob>()
        .register::<Handle>();
    insert::<Stack>()
        .values(&[
            Stack {
                name: "main".into(),
                title: "Main".into(),
            },
            Stack {
                name: "staging".into(),
                title: "Staging".into(),
            },
        ])
        .affected()
        .execute(&db)
        .expect("stacks inserted");
    insert::<Blob>()
        .value(&Blob {
            digest: VarBinary::new([1_u8, 2, 3, 4]).expect("fits"),
            size: 4,
        })
        .affected()
        .execute(&db)
        .expect("blob inserted");
    rupa::core::insert::<Handle>()
        .value(&Handle {
            name: VarChar::new("ada").expect("fits"),
            owner: 1,
        })
        .affected()
        .execute(&db)
        .expect("handle inserted");

    db
}

#[test]
fn by_id_methods_take_borrowed_text_and_bytes() {
    let db = key_db();
    let repo = StacksRepo::new(&db);
    let name: &str = "main";
    let digest: &[u8] = &[1, 2, 3, 4];

    let main = repo.by_name(name).expect("get runs");
    let owned = repo.by_owned_name(name.to_owned()).expect("get runs");
    let blob = repo.blob(digest).expect("get runs");
    let handle = repo.handle("ada").expect("get runs");

    assert_eq!(main.as_ref().map(|s| s.title.as_str()), Some("Main"));
    assert_eq!(owned, main);
    assert_eq!(blob.map(|b| b.size), Some(4));
    assert_eq!(handle.map(|h| h.owner), Some(1));
    assert_eq!(repo.by_name("nope").expect("get runs"), None);

    assert!(repo.remove("staging").expect("delete runs"));
    assert!(!repo.remove("staging").expect("delete runs"));
    assert_eq!(repo.remove_blob(digest).expect("delete runs"), 1);
}

#[test]
fn async_by_id_methods_take_borrowed_text() {
    let db = key_db().into_async();
    let repo: &dyn AsyncStacks = &AsyncStacksRepo::new(&db);
    let name = String::from("main");

    let found = pollster::block_on(repo.by_name(&name)).expect("get runs");
    let removed = pollster::block_on(repo.remove("staging")).expect("delete runs");

    assert_eq!(found.map(|s| s.name), Some(name));
    assert!(removed);
}

#[test]
fn a_key_its_id_cannot_hold_is_refused_by_the_method() {
    let db = key_db();
    let repo = StacksRepo::new(&db);

    let handle = repo.handle("much-too-long").expect_err("refused");
    let blob = repo.remove_blob(&[0; 5]).expect_err("refused");

    assert!(matches!(
        handle.result_error(),
        Some(&ResultError::Key(KeyError::Text(TooLong {
            max: 8,
            len: 13
        })))
    ));
    assert!(matches!(
        blob.result_error(),
        Some(&ResultError::Key(KeyError::Bytes(BytesTooLong {
            max: 4,
            len: 5
        })))
    ));
}

#[test]
fn core_lookups_take_borrowed_keys_without_the_facade() {
    let db = key_db();

    let found = rupa::core::get::<Handle>("ada")
        .execute(&db)
        .expect("get runs");
    let refused = rupa::core::get::<Handle>("much-too-long");

    assert_eq!(found.map(|h| h.owner), Some(1));
    let rendered = rupa_sql::render_query(&refused, &rupa::Postgres).map(|r| r.sql);
    assert!(
        matches!(&rendered, Err(rupa_sql::RenderError::Key(e)) if *e == KeyError::Text(TooLong {
            max: 8,
            len: 13
        })),
        "{rendered:?}"
    );
}

/// A setting keyed by its stack and its own key.
#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "entries", get, insert, delete)]
pub struct Entry {
    #[id]
    stack: VarChar<8>,
    #[id]
    key: String,
    value: String,
}

#[repository]
pub trait Entries {
    #[query(get)]
    fn entry(&self, key: (&str, &str)) -> Result<Option<Entry>, rupa::DatabaseError>;

    #[query(get)]
    fn entry_by_owned(
        &self,
        key: &(VarChar<8>, String),
    ) -> Result<Option<Entry>, rupa::DatabaseError>;

    #[query(delete, entity = Entry)]
    fn remove_entry(&self, key: (&str, &str)) -> Result<bool, rupa::DatabaseError>;
}

/// The same composite lookup as a dyn-compatible async repository.
#[repository]
pub trait AsyncEntries: Send + Sync {
    #[query(get)]
    async fn entry(&self, key: (&str, &str)) -> Result<Option<Entry>, rupa::DatabaseError>;
}

fn entry_db() -> MemoryDb {
    let mut db = MemoryDb::new();
    let entries =
        [("main", "a.b", "one"), ("dev", "a.b", "two")].map(|(stack, key, value)| Entry {
            stack: VarChar::new(stack).expect("fits"),
            key: key.into(),
            value: value.into(),
        });

    db.register::<Entry>();
    insert::<Entry>()
        .values(&entries)
        .affected()
        .execute(&db)
        .expect("entries inserted");

    db
}

#[test]
fn by_id_methods_take_borrowed_composite_keys() {
    let db = entry_db();
    let repo = EntriesRepo::new(&db);
    let owned = (VarChar::new("dev").expect("fits"), String::from("a.b"));

    let main = repo.entry(("main", "a.b")).expect("get runs");
    let dev = repo.entry_by_owned(&owned).expect("get runs");
    let missing = repo.entry(("main", "a.c")).expect("get runs");
    let refused = repo.entry(("much-too-long", "a.b")).expect_err("refused");

    assert_eq!(main.map(|e| e.value), Some("one".into()));
    assert_eq!(dev.map(|e| e.value), Some("two".into()));
    assert_eq!(missing, None);
    assert!(matches!(
        refused.result_error(),
        Some(&ResultError::Key(KeyError::Text(TooLong {
            max: 8,
            len: 13
        })))
    ));
    assert!(repo.remove_entry(("dev", "a.b")).expect("delete runs"));
    assert!(!repo.remove_entry(("dev", "a.b")).expect("delete runs"));
    assert!(repo.entry(("main", "a.b")).expect("get runs").is_some());
}

#[test]
fn async_by_id_methods_take_borrowed_composite_keys() {
    let db = entry_db().into_async();
    let repo: &dyn AsyncEntries = &AsyncEntriesRepo::new(&db);

    let found = pollster::block_on(repo.entry(("dev", "a.b"))).expect("get runs");

    assert_eq!(found.map(|e| e.value), Some("two".into()));
}
