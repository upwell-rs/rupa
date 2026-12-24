//! Building a catalog whose steps only the steps before them can judge on
//! MySQL: a set of an enum it only names, and a key over a column of a type
//! it only names.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnDef, ColumnType, Index, IndexColumn, Table, TypeRef};
use rupa_sql::{IndexRefusal, SchemaError};

use super::*;
use crate::fixtures::metadata;
use crate::{FoldError, FoldErrorKind, PlanSource};

const STATUS: TypeName = TypeName::new(None, "status", r#""status""#);

static STATUS_ENUM: CustomType = CustomType::enumeration(&["new", "paid"]).named(STATUS);

static STATUS_NAMED: CustomType = CustomType::by_name(STATUS);

static STATUS_SET: CustomType = CustomType::set(&STATUS_NAMED);

static TEXT_NAMED: CustomType = CustomType::by_name(TypeName::new(None, "text", r#""text""#));

const NOTES: TableRef = TableRef::new("notes");

/// `notes` with the one column `field` of `ty`.
fn notes(ty: &'static CustomType) -> Table {
    Table::at(NOTES).column(ColumnDef::new("field", ColumnType::Custom(ty)))
}

/// Creates the enum, and `notes` with a column that names it.
fn enum_and_notes() -> Plan {
    Plan::new()
        .create_type(&STATUS_ENUM)
        .create_table(notes(&STATUS_NAMED))
}

/// Adds the set column `flags` to `notes`.
fn flags() -> Plan {
    Plan::new().add_column_to(
        NOTES,
        ColumnDef::new("flags", ColumnType::Custom(&STATUS_SET)).nullable(),
    )
}

/// Keys `notes` over `field`, which the step only names.
fn key() -> Plan {
    Plan::new().create_index(Index::new(
        "notes_field",
        NOTES,
        [IndexColumn::untyped("field")],
    ))
}

/// Incremental `version` running `plan`, under the one policy MySQL has.
fn step(version: &'static str, plan: fn() -> Plan) -> Planned<Fixture> {
    let metadata = Box::leak(Box::new(Metadata {
        policy: Policy::NonTransactional,
        ..*metadata(version, MigrationKind::Incremental)
    }));

    Fixture::new(metadata, plan).planned()
}

/// What a MySQL user gets from the catalog of `first` and then `second`.
fn built(first: fn() -> Plan, second: fn() -> Plan) -> Result<(), ValidationError> {
    let steps = [step("1", first), step("2", second)];

    Catalog::new("primary", VersionScheme::Numbered, &steps)?.validate(Engine::MySql)
}

/// The refusal of step 1 of migration 2, which is all that is at fault.
fn refused(result: Result<(), ValidationError>) -> RenderError {
    let second = VersionScheme::Numbered.parse("2").expect("a version");
    let Err(ValidationError::Conflict(conflict)) = result else {
        panic!("a conflict: {result:?}");
    };
    let FoldError {
        migration,
        step,
        kind,
        ..
    } = *conflict;

    assert_eq!((migration, step), (PlanSource::Up(second), Some(1)));

    match *kind {
        FoldErrorKind::Render(error) => *error,
        other => panic!("a step MySQL can't write: {other}"),
    }
}

#[test]
fn mysql_leaves_what_only_earlier_migrations_tell_to_the_fold() {
    let set = built(enum_and_notes, flags);
    let unknown_set = built(|| Plan::new().create_table(notes(&TEXT_NAMED)), flags);
    let keyed = built(enum_and_notes, key);
    let unkeyable = built(|| Plan::new().create_table(notes(&TEXT_NAMED)), key);

    set.expect("the labels of the set are those of the earlier enum");

    let refusal = refused(unknown_set);

    assert!(
        matches!(
            &refusal,
            RenderError::Schema(schema) if matches!(
                &**schema,
                SchemaError::UnknownEnum { column: "flags", ty, dialect: DialectId::MySql }
                    if *ty == TypeRef::from(STATUS)
            )
        ),
        "{refusal:?}"
    );

    keyed.expect("MySQL keys the enum the name stands for");

    let refusal = refused(unkeyable);

    assert!(
        matches!(
            &refusal,
            RenderError::Schema(schema) if matches!(
                **schema,
                SchemaError::Index {
                    index: "notes_field",
                    dialect: DialectId::MySql,
                    reason: IndexRefusal::Unbounded {
                        column: "field",
                        ty: ColumnType::Text,
                    },
                }
            )
        ),
        "{refusal:?}"
    );
}
