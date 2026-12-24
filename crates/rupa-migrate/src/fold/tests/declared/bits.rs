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

    assert_eq!(
        declared_bits(&[create], Some(squashed)),
        ("new=0 open=0 done=1".to_owned(), untold("new"))
    );
    assert_eq!(declared_bits(&[other], Some(squashed)).1, untold("done"));
}

static UNNAMED: CustomType = CustomType::enumeration(&["new", "open"]).with_bits(&[1, 0]);

static UNNAMED_SET: CustomType = CustomType::set(&UNNAMED);

#[test]
fn an_enum_without_a_name_says_the_bits_of_its_sets() {
    for engine in Engine::ALL {
        let mut folder = Folder::new(engine);
        let plan = Plan::new().create_table(watched(&UNNAMED_SET));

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

/// What the enum said is of the rows before SQL gave the column another type.
#[cfg(feature = "schema")]
#[test]
fn a_column_sql_gives_another_type_has_no_bits_of_the_enum_before() {
    static MOVED: CustomType = CustomType::enumeration(&["new", "open"]).with_bits(&[0, 1]);
    static MOVED_SET: CustomType = CustomType::set(&MOVED);

    let create = Plan::new().create_table(watched(&UNNAMED_SET));
    let restate = Plan::new().sql("ALTER TABLE orders MODIFY seen SET('a', 'b') NOT NULL");
    let retype = Plan::new().sql("ALTER TABLE orders ALTER COLUMN seen TYPE text USING 'none'");
    let snapshot = Plan::new().create_table(watched(&MOVED_SET));
    let mut restated = Folder::new(Engine::MySql);
    let mut retyped = Folder::new(Engine::Postgres);
    let mut squashed = Folder::new(Engine::Postgres);

    for (folder, change) in [(&mut restated, &restate), (&mut retyped, &retype)] {
        folder.plan("1", &create).expect("the plan folds");
        folder.plan("2", change).expect("the change folds");

        assert_eq!(folder.unnamed_sets(), []);
    }

    squashed.plan("2", &snapshot).expect("the snapshot folds");
    squashed.cover(
        Some(&snapshot),
        [("1", &create), ("2", &retype)].map(|(name, plan)| (name, CoveredBody::Plan(plan, &[]))),
    );

    let sets = squashed.unnamed_sets();

    assert_eq!(sets.len(), 1);
    assert_eq!(
        (sets[0].bits.as_slice(), &sets[0].doubt),
        (&[0, 1][..], &None)
    );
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

/// A script that can't be read may have added labels before a step does, which
/// only a database of PostgreSQL shows.
#[test]
fn a_label_added_after_what_no_one_can_read_is_in_doubt_where_it_does_not_show() {
    let migrations = [
        up("1", create, None),
        up("2", unread, None),
        up("3", add_new, None),
    ];

    assert_eq!(followed_bits(Engine::Postgres, &migrations).1, None);
    assert_eq!(followed_bits(Engine::Sqlite, &migrations).1, untold("new"));
}

/// Where the step passes over a label that is there, the script may have added
/// it, in an order no one can tell.
#[cfg(feature = "schema")]
#[test]
fn a_label_added_unless_it_is_there_is_in_doubt_after_what_no_one_can_read() {
    let add = || Plan::new().sql("ALTER TYPE status ADD VALUE IF NOT EXISTS 'new' BEFORE 'open'");
    let followed = |migrations: &[_]| followed_bits(Engine::Postgres, migrations);
    let known = ("new=2 open=0 done=1".to_owned(), None);

    assert_eq!(
        followed(&[up("1", create, None), up("2", add, None)]),
        known
    );
    assert_eq!(
        followed(&[
            up("1", create, None),
            up("2", add_new, None),
            up("3", unread, None),
            up("4", add, None),
        ]),
        known
    );
    assert_eq!(
        followed(&[
            up("1", create, None),
            up("2", unread, None),
            up("3", add, None),
        ])
        .1,
        untold("new")
    );
}
