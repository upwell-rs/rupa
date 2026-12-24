use rupa::migrate::commands::{Command, Exit, Format, Redactor, Report};
use rupa::migrate::schema::TypeRef;
use rupa::migrate::{
    ApplyOptions, Error, Planned, RevertTarget, RunError, ValidationError, Version, Warning,
};
use rupa::sql::SchemaError;
use rupa::{DialectId, Execute as _, insert, select};

use super::support::{dialect, engine, history, planned, schema_refusal, version};
use super::{Harness, Session, catalog, operate};
use crate::migrations::fixture::{
    ADDRESS, Address, Parcel, ParcelState, Plans, UndonePlans, add_and_use_a_label, change_address,
    change_parcel_state, create_address, create_address_and_parcels, create_parcel_state,
    create_parcels, drop_a_used_type, drop_address, drop_parcels, rename_address, rename_place,
    restore_street, retype_a_used_field,
};

/// Labels of `parcel_state`, in their order.
const LABELS: &str = "SELECT count(*) FROM pg_enum e JOIN pg_type t ON t.oid = e.enumtypid \
     WHERE t.typname = 'parcel_state' AND e.enumlabel = ";

/// The position of the label `lost` among those of `parcel_state`.
const LOST_POSITION: &str =
    "SELECT array_position(enum_range(NULL::parcel_state), 'lost'::parcel_state)::bigint";

/// Whether the target holds a type `name` in its schema.
fn type_exists<H: Harness>(h: &H, name: &str) -> bool {
    h.count(&format!(
        "SELECT count(*) FROM pg_type WHERE typname = '{name}' AND typnamespace = 'public'::regnamespace"
    )) == 1
}

/// Whether the composite `ty` has a field `field`.
fn has_field<H: Harness>(h: &H, ty: &str, field: &str) -> bool {
    h.count(&format!(
        "SELECT count(*) FROM pg_attribute a JOIN pg_type t ON t.typrelid = a.attrelid \
         WHERE t.typname = '{ty}' AND a.attname = '{field}' AND NOT a.attisdropped"
    )) == 1
}

/// The migration and type of each warning that a composite's step ran
/// nothing on the harness's dialect.
fn skipped<H: Harness>(h: &H, warnings: &[Warning]) -> Vec<(Version, TypeRef)> {
    warnings
        .iter()
        .map(|warning| match warning {
            Warning::NoCompositeTypes {
                version,
                dialect: on,
                ty,
                ..
            } => {
                assert_eq!(*on, dialect(h));

                (*version, *ty)
            }
            other => panic!("expected only composite steps that ran nothing, got {other}"),
        })
        .collect()
}

/// On PostgreSQL, plans create an enum and a composite, a table uses both,
/// and later migrations add and rename a label, add, rename and drop a field
/// while the column uses the type, rename the type and back, and drop all of it.
pub(super) fn case_type_steps_create_and_change_types_on_postgres<H: Harness>(h: &mut H) {
    let everything = [
        Planned(Plans(planned::<H>("1"), create_parcels)),
        Planned(Plans(planned::<H>("2"), change_parcel_state)),
        Planned(Plans(planned::<H>("3"), change_address)),
        Planned(Plans(planned::<H>("4"), rename_address)),
        Planned(Plans(planned::<H>("5"), rename_place)),
        Planned(Plans(planned::<H>("6"), drop_parcels)),
    ];
    let written = Parcel {
        id: 1,
        state: ParcelState::InTransit,
        ship_to: Some(Address {
            street: Some("Main Street 1".into()),
            city: Some("Lund".into()),
        }),
    };

    if dialect(h) != DialectId::Postgres {
        return;
    }

    wait!(h, h.connect().apply(&catalog(&everything[..1])))
        .expect("the types and table are created");

    let session = h.connect();

    wait!(
        h,
        insert::<Parcel>()
            .value(&written)
            .affected()
            .execute(&session)
    )
    .expect("both types bind");

    let read = wait!(h, select::<Parcel>().all().execute(&session)).expect("both types decode");

    assert_eq!(read, [written]);

    let report = wait!(h, h.connect().apply(&catalog(&everything[..4]))).expect("the types change");

    assert_eq!(report.warnings, []);
    assert_eq!(h.count(LOST_POSITION), 1, "`lost` comes first");
    assert_eq!(h.count(&format!("{LABELS}'in-transit'")), 0);
    assert_eq!(
        h.count("SELECT count(*) FROM parcels WHERE state = 'shipped'"),
        1,
        "the row's label is renamed with the type's"
    );
    assert!(has_field(h, "place", "line") && !has_field(h, "place", "street"));
    assert!(!has_field(h, "place", "zip"));
    assert!(type_exists(h, "place") && !type_exists(h, "address"));

    wait!(h, h.connect().apply(&catalog(&everything)))
        .expect("the type is renamed back, then the table and types are dropped");

    assert!(!type_exists(h, "address") && !type_exists(h, "parcel_state"));
}

/// PostgreSQL refuses a new label used in the transaction that adds it and
/// a field's new type while a column uses the composite. Each fails its
/// migration and leaves the earlier one.
pub(super) fn case_postgres_refuses_what_its_type_steps_cannot_do<H: Harness>(h: &mut H) {
    let refusals: [fn() -> rupa::migrate::Plan; 2] = [add_and_use_a_label, retype_a_used_field];

    if dialect(h) != DialectId::Postgres {
        return;
    }

    for refused in refusals {
        let entries = [
            Planned(Plans(planned::<H>("1"), create_parcels)),
            Planned(Plans(planned::<H>("2"), refused)),
        ];

        h.reset();

        let result = wait!(h, h.connect().apply(&catalog(&entries)));

        assert!(
            matches!(&result, Err(RunError::Migration { version: failed, .. }) if *failed == version("2")),
            "{result:?}"
        );
        assert_eq!(history(h), ["1"]);
        assert!(type_exists(h, "parcel_state") && type_exists(h, "address"));
        assert!(has_field(h, "address", "street"));
        assert_eq!(h.count(&format!("{LABELS}'lost'")), 0);
    }
}

/// PostgreSQL only, whose types the others don't have: dropping a type that
/// a column uses is refused from the catalog alone, naming the column,
/// before the target is touched.
pub(super) fn case_dropping_a_used_type_is_refused_before_acquisition<H: Harness>(h: &mut H) {
    let entries = [
        Planned(Plans(planned::<H>("1"), create_parcels)),
        Planned(Plans(planned::<H>("2"), drop_a_used_type)),
    ];

    if dialect(h) != DialectId::Postgres {
        return;
    }

    let result = wait!(h, h.connect().apply(&catalog(&entries)));
    let Err(RunError::Infrastructure {
        source: Error::Validation(ValidationError::Conflict(conflict)),
        ..
    }) = &result
    else {
        panic!("the drop is refused before acquisition: {result:?}");
    };

    assert_eq!(
        conflict.to_string(),
        "migration 2, step 1: type `parcel_state` is still used by column `state` of table `parcels`"
    );
    assert!(!h.table_exists("_rupa_migrations"), "nothing was touched");
    assert!(!type_exists(h, "parcel_state"));
}

/// Without composite types, a composite's steps run nothing, and `validate`
/// (of every up and down plan), `plan`, `apply`, a revert and its plan warn
/// of each. PostgreSQL runs them
/// and warns of nothing.
pub(super) fn case_a_composites_steps_warn_where_they_run_nothing<H: Harness>(h: &mut H) {
    let entries = [
        Planned(UndonePlans(planned::<H>("1"), create_address, drop_address)),
        Planned(UndonePlans(
            planned::<H>("2"),
            change_address,
            restore_street,
        )),
        Planned(UndonePlans(planned::<H>("3"), rename_address, rename_place)),
    ];
    let steps = catalog(&entries);
    let postgres = dialect(h) == DialectId::Postgres;
    let place = TypeRef::named("place");
    let expected = match postgres {
        true => Vec::new(),
        false => vec![
            (version("1"), ADDRESS),
            (version("2"), ADDRESS),
            (version("2"), ADDRESS),
            (version("2"), ADDRESS),
            (version("3"), ADDRESS),
        ],
    };
    let undone = match postgres {
        true => Vec::new(),
        false => vec![(version("3"), place)],
    };
    let checked = match postgres {
        true => Vec::new(),
        false => vec![
            (version("1"), ADDRESS),
            (version("1"), ADDRESS),
            (version("2"), ADDRESS),
            (version("2"), ADDRESS),
            (version("2"), ADDRESS),
            (version("2"), ADDRESS),
            (version("3"), ADDRESS),
            (version("3"), place),
        ],
    };
    let validated = operate(h, &steps, &Command::Validate(Some(engine(h))));
    let planned_run = operate(h, &steps, &Command::Plan(ApplyOptions::DEFAULT));
    let applied = operate(h, &steps, &Command::Apply(ApplyOptions::DEFAULT));
    let revert_plan = operate(h, &steps, &Command::RevertPlan(RevertTarget::Last(1)));
    let reverted = operate(h, &steps, &Command::Revert(RevertTarget::Last(1)));
    let json: serde_json::Value =
        serde_json::from_str(&applied.render(Format::Json, &Redactor::new())).expect("JSON");
    let human = applied.render(Format::Human, &Redactor::new());

    assert_eq!(validated.exit(), Exit::Success, "{validated:?}");
    assert_eq!(
        skipped(h, validated.warnings()),
        checked,
        "validate checks every plan, up and down"
    );

    for outcome in [&planned_run, &applied] {
        assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
        assert_eq!(
            skipped(h, outcome.warnings()),
            expected,
            "{}",
            outcome.command
        );
    }

    for outcome in [&revert_plan, &reverted] {
        assert_eq!(outcome.exit(), Exit::Success, "{outcome:?}");
        assert_eq!(
            skipped(h, outcome.warnings()),
            undone,
            "{}",
            outcome.command
        );
    }

    assert!(matches!(&validated.report, Some(Report::Validated { .. })));
    assert_eq!(
        json["warnings"].as_array().map(Vec::len),
        Some(expected.len())
    );
    assert_eq!(
        human.matches("warning: ").count(),
        expected.len(),
        "{human}"
    );
    assert_eq!(history(h), ["1", "2"]);

    if postgres {
        assert!(type_exists(h, "address") && has_field(h, "address", "line"));
    }
}

/// Without composite types, a column of one is refused before the target is
/// acquired, and so is any step of an enum type.
pub(super) fn case_type_steps_fail_typed_elsewhere_before_acquisition<H: Harness>(h: &mut H) {
    let composite = [Planned(Plans(
        planned::<H>("1"),
        create_address_and_parcels,
    ))];
    let enumeration = [Planned(Plans(planned::<H>("1"), create_parcel_state))];
    let dialect = dialect(h);

    if dialect == DialectId::Postgres {
        return;
    }

    assert_eq!(
        schema_refusal(wait!(h, h.connect().apply(&catalog(&composite)))),
        SchemaError::UnsupportedType {
            column: "ship_to",
            kind: "composite",
            dialect,
            reason: "only PostgreSQL has composite types",
        }
    );
    assert_eq!(
        schema_refusal(wait!(h, h.connect().apply(&catalog(&enumeration)))),
        SchemaError::EnumTypeStep {
            ty: TypeRef::named("parcel_state"),
            dialect,
        }
    );
    assert!(!h.table_exists("_rupa_migrations"));
    assert!(!h.table_exists("parcels"));
}
