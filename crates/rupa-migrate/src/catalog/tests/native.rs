use super::plans::{assert_distinct_digests, plan_digest, planless};
use super::*;
use crate::Operation;

const CREATE: &str = r#"CREATE EXTENSION IF NOT EXISTS "pg_trgm""#;

fn native() -> Plan {
    Plan::new().native(Engine::Postgres, CREATE)
}

#[test]
fn a_native_operation_runs_only_on_its_engine() {
    let migrations = [Planned(Fixture::new(planless(), native))];
    let catalog =
        Catalog::new("primary", VersionScheme::Numbered, &migrations).expect("valid catalog");

    assert!(catalog.validate(Engine::Postgres).is_ok());
    assert!(matches!(
        catalog.validate(Engine::Sqlite),
        Err(ValidationError::Native {
            engine: Engine::Postgres,
            dialect: DialectId::Sqlite,
        })
    ));

    for dialect in [DialectId::MySql, DialectId::Memory] {
        assert!(matches!(
            catalog.check(dialect, &[Policy::TransactionalRequired]),
            Err(ValidationError::Native { engine: Engine::Postgres, dialect: refused })
                if refused == dialect
        ));
    }

    assert_eq!(
        catalog
            .validate(Engine::Sqlite)
            .expect_err("SQLite refuses PostgreSQL scripts")
            .to_string(),
        "a native postgresql script cannot run on a Sqlite session"
    );
}

#[test]
fn a_native_operation_renders_as_its_normalized_script() {
    let operation = Operation::Native {
        engine: Engine::Postgres,
        sql: "\u{feff}CREATE EXTENSION IF NOT EXISTS \"pg_trgm\"\r\n".into(),
    };

    assert_eq!(
        render(&operation, DialectId::Postgres).expect("PostgreSQL renders its own script"),
        "CREATE EXTENSION IF NOT EXISTS \"pg_trgm\"\n"
    );
}

#[test]
fn a_native_operation_is_checksummed_by_engine_and_script() {
    let variants: [fn() -> Plan; 5] = [
        native,
        || Plan::new().native(Engine::MySql, CREATE),
        || {
            Plan::new().native(
                Engine::Postgres,
                r#"CREATE EXTENSION IF NOT EXISTS "btree_gist""#,
            )
        },
        || Plan::new().sql(CREATE),
        || Plan::new().native(Engine::Postgres, CREATE).sql("SELECT 1"),
    ];

    assert_distinct_digests(
        &variants,
        "a native operation's engine and script are its identity",
    );
    assert_eq!(
        plan_digest(native),
        plan_digest(|| Plan::new().native(Engine::Postgres, String::from(CREATE))),
        "a borrowed and an owned script are the same operation"
    );
}

/// Pins the native operation's encoding: the `native` tag, the engine's
/// stable name and the normalized script, independent of every other
/// engine. Changing it changes applied checksums: it needs a new
/// `CHECKSUM_FORMAT`, never an updated expectation.
#[test]
fn native_operation_encoding_is_stable() {
    assert_eq!(
        plan_digest(native).to_string(),
        "e15e195a04966d5f441abe38b2ae1031d92d9f88af11311021dc8a1f79440f99"
    );
}
