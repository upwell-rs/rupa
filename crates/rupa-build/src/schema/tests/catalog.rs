//! Generating from a catalog: the enums its plans declare, and what it
//! refuses.

use rupa_migrate::{Engine, Plan, SchemaEffect};

use super::history::{
    Step, create, extend, first, from_catalog, planned, scripted, second, second_snapshot,
};
use super::*;

const ENGINES: [Engine; 3] = [Engine::Postgres, Engine::MySql, Engine::Sqlite];

fn enum_steps() -> [Step; 2] {
    [planned(first(), create), planned(second(), extend)]
}

#[test]
fn an_enum_a_plan_creates_is_one_rust_enum_on_every_engine() {
    for engine in ENGINES {
        let source =
            from_catalog(&enum_steps(), SchemaOptions::new(engine)).expect("the catalog generates");

        assert_eq!(
            source.matches("pub enum ").count(),
            1,
            "{engine:?}: {source}"
        );
        assert!(
            source.contains("pub enum Status {")
                && source.contains("New = 2,")
                && source.contains("Open = 0,")
                && source.contains("Done = 1,"),
            "{engine:?}: each variant keeps the bit of its label: {source}"
        );
        assert!(
            source.contains("pub status: Status,")
                && source.contains("::enumset::EnumSet<Status>")
                && source.contains("::std::option::Option<Status>"),
            "{engine:?}: {source}"
        );
    }
}

#[test]
fn options_give_a_column_of_a_declared_enum_an_enum_of_its_own() {
    let options = SchemaOptions::new(Engine::Sqlite)
        .enumeration("Shown", EnumOptions::new().of("invoices.status"));
    let source = from_catalog(&enum_steps(), options).expect("the catalog generates");

    assert!(
        source.contains("pub enum Shown {") && source.contains("pub enum Status {"),
        "{source}"
    );
}

#[test]
fn a_declared_enum_no_column_uses_is_generated_too() {
    let options = SchemaOptions::new(Engine::Sqlite).skip("orders");
    let source = from_catalog(&[planned(first(), create)], options).expect("generates");

    assert!(
        source.contains("pub enum Status {") && source.contains("No column uses it."),
        "{source}"
    );
}

#[test]
fn a_scripted_migration_needs_the_header() {
    let steps = |effect| [planned(first(), create), scripted(second(), effect)];
    let error = from_catalog(
        &steps(SchemaEffect::Analyzed),
        SchemaOptions::new(Engine::Sqlite),
    )
    .expect_err("its code can't be read");

    assert!(
        matches!(
            &error,
            Error::Schema(SchemaError::Scripted { migration }) if migration == "migration 2"
        ),
        "{error}"
    );
    from_catalog(
        &steps(SchemaEffect::None),
        SchemaOptions::new(Engine::Sqlite),
    )
    .expect("the header skips it");
}

#[test]
fn a_native_step_of_another_engine_is_refused() {
    let steps = [planned(first(), || {
        Plan::new().native(Engine::Postgres, "CREATE EXTENSION citext")
    })];
    let error =
        from_catalog(&steps, SchemaOptions::new(Engine::MySql)).expect_err("MySQL can't run it");

    assert!(
        matches!(
            error,
            Error::Schema(SchemaError::Native {
                native: Engine::Postgres,
                engine: Engine::MySql,
                ..
            })
        ),
        "{error}"
    );
}

#[test]
fn folding_starts_from_the_newest_snapshot() {
    let steps = [
        scripted(first(), SchemaEffect::Analyzed),
        planned(second_snapshot(), create),
    ];
    let source = from_catalog(&steps, SchemaOptions::new(Engine::Postgres))
        .expect("the snapshot covers the script");

    assert!(source.contains("pub struct Orders {"), "{source}");
}

#[test]
fn a_step_that_cannot_follow_is_refused_with_its_line() {
    let steps = [planned(first(), || {
        Plan::new().sql("CREATE TABLE a (id int);\nDROP TABLE b;")
    })];
    let error = from_catalog(&steps, SchemaOptions::new(Engine::Postgres))
        .expect_err("there is no table b");
    let message = error.to_string();

    assert!(
        matches!(error, Error::Schema(SchemaError::Catalog(_)))
            && message.contains("line 2")
            && message.contains("first statement"),
        "{message}"
    );
}

#[test]
fn a_catalog_needs_options_for_its_engine() {
    let steps = enum_steps();
    let error = Migrations::from_catalog(&history::catalog(&steps))
        .generate()
        .expect_err("no engine is named");

    assert!(
        matches!(error, Error::Schema(SchemaError::CatalogOptions)),
        "{error}"
    );
}
