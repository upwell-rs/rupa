//! Which bit a set keeps for each label.

use super::*;

#[test]
fn a_label_has_the_next_bit_wherever_it_is_added() {
    assert_eq!(
        declared_bits(&[create, add_new], None),
        ("new=2 open=0 done=1".to_owned(), None)
    );
}

#[test]
fn a_renamed_label_keeps_its_bit() {
    assert_eq!(
        declared_bits(&[create, start, add_new_first], None),
        ("new=2 started=0 done=1".to_owned(), None)
    );
}

/// Adds `new` before `started`.
fn add_new_first() -> Plan {
    Plan::new().alter_type(
        STATUS,
        TypeChange::AddValue {
            value: "new",
            position: ValuePosition::Before("started"),
        },
    )
}

#[test]
fn a_snapshot_leaves_the_labels_the_bits_they_were_added_with() {
    assert_eq!(
        declared_bits(&[create, add_new], Some(squashed)),
        ("new=2 open=0 done=1".to_owned(), None)
    );
}

#[test]
fn an_enum_of_the_application_says_its_bits() {
    let one = || Plan::new().create_type(&SAID);
    let set = || {
        Plan::new()
            .create_type(&LATER)
            .create_table(typed("orders", &LATER, &SAID_SET))
    };
    let said = ("new=2 open=0 done=1".to_owned(), None);

    assert_eq!(declared_bits(&[one], None), said);
    assert_eq!(declared_bits(&[set], None), said);
    assert_eq!(declared_bits(&[create, add_new, set_later], None), said);
    assert_eq!(declared_bits(&[one], Some(squashed_by_hand)), said);
}

/// The enum again, in no order that tells its bits.
fn squashed_by_hand() -> Plan {
    Plan::new().create_type(&LATER)
}

/// A later table of a set whose enum says its bits.
fn set_later() -> Plan {
    Plan::new().create_table(typed("invoices", &LATER, &SAID_SET))
}

#[test]
fn enums_that_say_other_bits_contradict_each_other() {
    let created = || Plan::new().create_type(&CREATED_BY_APP);
    let moved = || Plan::new().create_table(typed("orders", &MOVED, &LATER_SET));
    let snapshot = || Plan::new().create_type(&MOVED);
    let contradicted = |label: &str| Some(BitDoubt::Contradicted(label.to_owned()));

    assert_eq!(
        declared_bits(&[created, add_new, moved], None).1,
        contradicted("done")
    );
    assert_eq!(
        declared_bits(&[created, add_new], Some(snapshot)).1,
        contradicted("done")
    );
}

#[test]
fn a_label_no_covered_migration_tells_of_is_in_doubt() {
    let other = || Plan::new().create_table(notes().comment("no enum"));
    let untold = |label: &str| Some(BitDoubt::Untold(label.to_owned()));

    assert_eq!(
        declared_bits(&[create], Some(squashed)),
        ("new=0 open=0 done=1".to_owned(), untold("new"))
    );
    assert_eq!(declared_bits(&[other], Some(squashed)).1, untold("done"));
}

#[test]
fn an_enum_without_a_name_says_the_bits_of_its_sets() {
    static UNNAMED: CustomType = CustomType::enumeration(&["new", "open"]).with_bits(&[1, 0]);
    static SET: CustomType = CustomType::set(&UNNAMED);

    for engine in Engine::ALL {
        let mut folder = Folder::new(engine);
        let plan = Plan::new().create_table(
            Table::named("orders").column(ColumnDef::new("seen", ColumnType::Custom(&SET))),
        );

        folder.plan("1", &plan).expect("the plan folds");

        let sets = folder.unnamed_sets();

        assert_eq!(sets.len(), 1, "{engine:?}");
        assert_eq!(
            (sets[0].table.as_str(), sets[0].column.as_str()),
            ("orders", "seen")
        );
        assert_eq!(sets[0].bits, [1, 0]);
        assert_eq!(folder.declared_enums(), []);
    }
}

#[test]
fn a_dropped_postgres_type_leaves_its_sets_their_bits() {
    let drop = || {
        Plan::new()
            .drop_table(TableRef::new("shown"))
            .drop_type(STATUS, TypeKind::Enum)
    };
    let create = || {
        Plan::new()
            .create_type(&SAID)
            .create_table(
                Table::named("orders")
                    .column(ColumnDef::new("seen", ColumnType::Custom(&LATER_SET))),
            )
            .create_table(typed("shown", &SAID, &SAID_SET))
    };
    let enums = declared(Engine::Postgres, &[create, drop], None);

    assert_eq!(enums.len(), 1);
    assert_eq!(bits(&enums[0]), ("new=2 open=0 done=1".to_owned(), None));
}
