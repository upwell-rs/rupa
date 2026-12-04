//! `#[query(upsert, ..)]`: insert-or-update methods on a repository.

use rupa::Upserted;

use super::*;

#[derive(Debug, Clone, PartialEq, Entity, Insertable, Updatable)]
#[entity(table = "settings", unique_keys("settings_stack_key" = (stack, key)), get, insert, update_columns)]
pub struct Setting {
    #[id(generated)]
    id: i64,
    stack: String,
    key: String,
    value: String,
}

#[derive(Insertable)]
#[insertable(entity = Setting)]
pub struct NewSetting {
    stack: String,
    key: String,
    value: String,
}

fn new(stack: &str, key: &str, value: &str) -> NewSetting {
    NewSetting {
        stack: stack.into(),
        key: key.into(),
        value: value.into(),
    }
}

#[repository]
pub trait SettingRepository {
    #[query(upsert, entity = Setting, on = (stack, key), update = value)]
    fn put(&self, setting: &NewSetting) -> Result<u64, rupa::DatabaseError>;

    #[query(upsert, entity = Setting, on_constraint = "settings_stack_key", do_nothing)]
    fn put_if_absent(&self, setting: &NewSetting) -> Result<Upserted, rupa::DatabaseError>;

    #[query(upsert, entity = Setting, on = (stack, key), update = value)]
    fn put_many(&self, settings: &[NewSetting]) -> Result<u64, rupa::DatabaseError>;

    #[query(upsert, entity = Setting, on = (stack, key), update = (value), returning)]
    fn put_returning(&self, setting: &NewSetting) -> Result<Option<Setting>, rupa::DatabaseError>;

    #[query(upsert, on = (stack, key), update = value)]
    fn save(&self, setting: &Setting) -> Result<bool, rupa::DatabaseError>;

    #[query(upsert, on = (stack, key), update = value)]
    fn save_outcome(&self, setting: &Setting) -> Result<rupa::Upserted, rupa::DatabaseError>;
}

#[test]
fn upsert_methods_insert_update_and_skip() {
    let mut db = MemoryDb::new();
    db.register::<Setting>();
    let repo = SettingRepositoryRepo::new(db);

    assert_eq!(
        repo.put(&new("prod", "theme", "dark")).expect("put runs"),
        1
    );
    assert_eq!(
        repo.put(&new("prod", "theme", "light")).expect("put runs"),
        1
    );
    assert_eq!(
        repo.put_if_absent(&new("prod", "theme", "ignored"))
            .expect("put_if_absent runs"),
        Upserted::Skipped
    );
    assert_eq!(
        repo.put_if_absent(&new("prod", "lang", "en"))
            .expect("put_if_absent runs"),
        Upserted::Inserted
    );
    assert_eq!(
        repo.put_many(&[new("prod", "lang", "de"), new("dev", "lang", "en")])
            .expect("put_many runs"),
        2
    );

    let stored = repo
        .put_returning(&new("prod", "theme", "blue"))
        .expect("put_returning runs")
        .expect("the stored row comes back");

    assert_eq!(stored.value, "blue");
    assert!(
        repo.save(&Setting {
            value: "green".into(),
            ..stored.clone()
        })
        .expect("save runs")
    );
    assert_eq!(
        repo.save_outcome(&Setting {
            value: "red".into(),
            ..stored
        })
        .expect("save_outcome runs"),
        Upserted::Updated,
        "a qualified `rupa::Upserted` is recognised too"
    );
}
