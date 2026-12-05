//! Writes of one value built once: an insert, upsert, update or delete
//! binds the values it lends to a statement built on its first call. An
//! update that leaves a column unchanged builds its own.

use std::borrow::Cow;

use rupa::core::ir::{Binding, Slot};

use super::*;

/// A row written back whole, by id.
#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(
    table = "members",
    unique_keys(),
    get,
    insert,
    update,
    update_columns,
    delete
)]
pub struct Member {
    #[id]
    id: i64,
    email: String,
    nickname: Option<String>,
}

/// A member signing up, borrowing what it writes.
#[derive(Insertable)]
#[insertable(entity = Member)]
pub struct SignUp<'a> {
    id: i64,
    email: &'a str,
    nickname: Option<&'a str>,
}

/// A patch: each field set, cleared or left as it is.
#[derive(Updatable)]
#[updatable(entity = Member)]
pub struct Rename<'a> {
    #[id]
    id: i64,
    email: Option<Cow<'a, str>>,
    nickname: Option<Option<&'a str>>,
}

#[repository]
pub trait Members {
    #[query(get)]
    fn find(&self, id: i64) -> Result<Option<Member>, rupa::DatabaseError>;

    #[query(insert)]
    fn join(&self, sign_up: &SignUp<'_>) -> Result<u64, rupa::DatabaseError>;

    #[query(insert)]
    fn add(&self, member: &Member) -> Result<bool, rupa::DatabaseError>;

    #[query(insert)]
    fn add_all(&self, members: &[Member]) -> Result<u64, rupa::DatabaseError>;

    #[query(upsert, on = id, update = email)]
    fn save_email(&self, member: &Member) -> Result<u64, rupa::DatabaseError>;

    #[query(update)]
    fn save(&self, member: &Member) -> Result<bool, rupa::DatabaseError>;

    #[query(update)]
    fn rename(&self, patch: &Rename<'_>) -> Result<u64, rupa::DatabaseError>;

    #[query(delete)]
    fn remove(&self, member: &Member) -> Result<bool, rupa::DatabaseError>;

    #[query(delete, entity = Member)]
    fn remove_id(&self, id: i64) -> Result<bool, rupa::DatabaseError>;

    #[query(delete, entity = Member, filter = email == $email)]
    fn remove_email(&self, email: &str) -> Result<u64, rupa::DatabaseError>;
}

/// The same writes, async and dyn-compatible.
#[repository]
pub trait AsyncMembers: Send + Sync {
    #[query(insert)]
    async fn join(&self, sign_up: &SignUp<'_>) -> Result<u64, rupa::DatabaseError>;

    #[query(update)]
    async fn rename(&self, patch: &Rename<'_>) -> Result<u64, rupa::DatabaseError>;

    #[query(delete)]
    async fn remove(&self, member: &Member) -> Result<bool, rupa::DatabaseError>;
}

fn member(id: i64, email: &str, nickname: Option<&str>) -> Member {
    Member {
        id,
        email: email.into(),
        nickname: nickname.map(Into::into),
    }
}

fn member_db() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Member>();

    db
}

#[test]
fn each_write_binds_its_own_values() {
    let db = member_db();
    let repo = MembersRepo::new(&db);
    let ada = member(1, "ada@x", Some("ada"));

    let joined = repo
        .join(&SignUp {
            id: 2,
            email: "bob@x",
            nickname: None,
        })
        .expect("insert runs");
    let added = repo.add(&ada).expect("insert runs");
    let several = repo
        .add_all(&[member(3, "cy@x", None), member(4, "di@x", None)])
        .expect("insert runs");
    let saved = repo
        .save(&member(2, "bob@y", Some("bob")))
        .expect("update runs");
    let upserted = repo
        .save_email(&member(3, "cy@y", Some("ignored")))
        .expect("upsert runs");

    assert_eq!((joined, added, several), (1, true, 2));
    assert!(saved);
    assert_eq!(upserted, 1);
    assert_eq!(
        repo.find(2).expect("get runs"),
        Some(member(2, "bob@y", Some("bob")))
    );
    assert_eq!(
        repo.find(3).expect("get runs"),
        Some(member(3, "cy@y", None)),
        "only the email is updated on conflict"
    );
}

#[test]
fn a_patch_setting_every_column_binds_and_one_leaving_some_builds_its_own() {
    let db = member_db();
    let repo = MembersRepo::new(&db);
    let email = String::from("ada@y");

    repo.add(&member(1, "ada@x", Some("ada")))
        .expect("insert runs");

    let whole = repo
        .rename(&Rename {
            id: 1,
            email: Some(Cow::Borrowed(&email)),
            nickname: Some(None),
        })
        .expect("update runs");
    let after_whole = repo.find(1).expect("get runs");
    let part = repo
        .rename(&Rename {
            id: 1,
            email: None,
            nickname: Some(Some("a")),
        })
        .expect("update runs");
    let after_part = repo.find(1).expect("get runs");

    assert_eq!(whole, 1);
    assert_eq!(after_whole, Some(member(1, "ada@y", None)));
    assert_eq!(part, 1);
    assert_eq!(after_part, Some(member(1, "ada@y", Some("a"))));
}

#[test]
fn deletes_bind_the_key_or_the_condition() {
    let db = member_db();
    let repo = MembersRepo::new(&db);
    let members = [
        member(1, "ada@x", None),
        member(2, "bob@x", None),
        member(3, "cy@x", None),
    ];

    repo.add_all(&members).expect("insert runs");

    let by_entity = repo.remove(&members[0]).expect("delete runs");
    let again = repo.remove(&members[0]).expect("delete runs");
    let by_id = repo.remove_id(2).expect("delete runs");
    let by_email = repo.remove_email("cy@x").expect("delete runs");

    assert_eq!((by_entity, again, by_id, by_email), (true, false, true, 1));
    assert_eq!(repo.find(3).expect("get runs"), None);
}

#[test]
fn async_writes_bind_their_values_on_every_path() {
    let db = member_db().into_async();
    let concrete = AsyncMembersRepo::new(&db);
    let shared: &dyn AsyncMembers = &concrete;
    let bob = member(2, "bob@x", None);

    pollster::block_on(async {
        let joined = concrete
            .join(&SignUp {
                id: 2,
                email: "bob@x",
                nickname: None,
            })
            .await
            .expect("insert runs");
        let whole = shared
            .rename(&Rename {
                id: 2,
                email: Some(Cow::Borrowed("bob@y")),
                nickname: Some(Some("bob")),
            })
            .await
            .expect("update runs");
        let part = shared
            .rename(&Rename {
                id: 2,
                email: Some(Cow::Borrowed("bob@x")),
                nickname: None,
            })
            .await
            .expect("update runs");
        let removed = shared.remove(&bob).await.expect("delete runs");

        assert_eq!((joined, whole, part), (1, 1, 1));
        assert!(removed);
    });
}

#[test]
fn single_row_writes_are_listed_with_a_slot_per_value() {
    let statics = <dyn Members>::__rupa_statics();
    let slots = statics
        .iter()
        .map(|(method, statement)| (*method, statement.statement().expect("builds").slot_count()))
        .collect::<Vec<_>>();

    assert_eq!(
        slots,
        [
            ("find", 1),
            ("join", 3),
            ("add", 3),
            ("save_email", 3),
            ("save", 3),
            ("rename", 3),
            ("remove", 1),
            ("remove_id", 1),
            ("remove_email", 1),
        ],
        "`add_all` writes several rows, built per call"
    );
}

#[test]
fn an_update_sets_its_slots_then_keys_by_the_slots_after() {
    let statics = <dyn Members>::__rupa_statics();
    let (_, save) = statics
        .iter()
        .find(|(method, _)| *method == "save")
        .expect("save is built once");
    let prepared =
        rupa_sql::prepare(save.statement().expect("builds"), &rupa::Postgres).expect("renders");

    assert_eq!(
        &**prepared.sql(),
        "UPDATE \"members\" SET \"email\" = $1, \"nickname\" = $2 WHERE \"id\" = $3"
    );
    assert_eq!(
        prepared.bindings(),
        [
            Binding::Slot(Slot(0)),
            Binding::Slot(Slot(1)),
            Binding::Slot(Slot(2))
        ]
    );
}

#[test]
fn verify_renders_every_write_for_every_dialect() {
    rupa::verify!(Members, AsyncMembers);
}
