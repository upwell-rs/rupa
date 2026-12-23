//! What is still certain of the bits after a migration that can't be read, or
//! that a snapshot stands for.

use super::*;

/// [`CREATED`] with a label no step that can be read has added.
static LISTED_LATE: CustomType = status(&["late", "open", "done"]);

static LISTED_LATE_SET: CustomType = CustomType::set(&LISTED_LATE);

/// The enum with bits that leave some free.
static SPARSE: CustomType = LATER.with_bits(&[5, 0, 1]);

static SPARSE_SET: CustomType = CustomType::set(&SPARSE);

/// The script may have made the type, or another column of it, with its labels
/// in another order.
#[test]
fn an_enum_only_columns_name_is_in_doubt_after_what_no_one_can_read() {
    let watch = || Plan::new().create_table(watched(&LATER_SET));

    for engine in [Engine::Postgres, Engine::Sqlite] {
        let after = |plan| followed_bits(engine, &[up("1", unread, None), up("2", plan, None)]);

        assert_eq!(after(watch).1, untold("done"), "{engine:?}");
        assert_eq!(after(watch_said), (SAID_BITS.to_owned(), None));
    }
}

/// An enum that lists what is known may lack what the script added.
#[test]
fn an_enum_that_lists_the_known_labels_does_not_settle_what_no_one_can_read() {
    let list = || Plan::new().create_table(typed("invoices", &LATER, &LATER_SET));
    let say = || Plan::new().create_table(typed("invoices", &SAID, &SAID_SET));
    let after = |plan| {
        followed_bits(
            Engine::Sqlite,
            &[
                up("1", create, None),
                up("2", unread, None),
                up("3", add_new, None),
                up("4", plan, None),
            ],
        )
    };

    assert_eq!(after(list).1, untold("new"));
    assert_eq!(after(say), (SAID_BITS.to_owned(), None));
}

/// The type may have `late` or not, so no one knows how many come before.
#[test]
fn a_label_added_after_one_in_doubt_is_in_doubt() {
    let list = || Plan::new().create_table(typed("invoices", &LISTED_LATE, &LISTED_LATE_SET));
    let say = || Plan::new().create_table(watched(&CREATED_BY_APP_SET));
    let clear = || Plan::new().drop_table(TableRef::new("invoices"));
    let bits = followed_bits(
        Engine::Postgres,
        &[
            up("1", unread, None),
            up("2", list, None),
            up("3", say, None),
            up("4", add_new, None),
            up("5", clear, None),
        ],
    );

    assert_eq!(bits.1, untold("new"));
}

/// The script may have added `late`, so rows may have it when the enum that
/// lists it gives way to a type without it.
#[test]
fn a_label_a_set_may_have_is_not_forgotten_with_the_enum_that_lists_it() {
    let list = || {
        Plan::new()
            .create_table(watched(&CREATED_BY_APP_SET))
            .create_table(typed("invoices", &LISTED_LATE, &LISTED_LATE_SET))
    };
    let make = || Plan::new().create_type(&CREATED_BY_APP);
    let bits = followed_bits(
        Engine::Postgres,
        &[
            up("1", unread, None),
            up("2", list, None),
            up("3", make, None),
        ],
    );

    assert_eq!(bits.1, contradicted("late"));
}

/// The script added `soon`, which is `late` once it is renamed: `new` comes
/// after it, but no one knows of how many others.
#[test]
fn a_label_renamed_from_one_no_one_knows_of_is_in_doubt() {
    let list = || Plan::new().create_table(typed("invoices", &LISTED_LATE, &LISTED_LATE_SET));
    let squashed = || {
        Plan::new()
            .create_type(&LISTED)
            .create_table(typed("orders", &LISTED, &LISTED_SET))
            .create_table(typed("invoices", &LISTED, &LISTED_SET))
    };
    let rename_and_add = || {
        let rename = TypeChange::RenameValue {
            from: "soon",
            to: "late",
        };

        Plan::new().alter_type(STATUS, rename).alter_type(
            STATUS,
            TypeChange::AddValue {
                value: "new",
                position: ValuePosition::Before("open"),
            },
        )
    };
    let bits = followed_bits(
        Engine::Postgres,
        &[
            up("1", create, None),
            up("2", list, None),
            up("3", unread, None),
            up("4", rename_and_add, None),
            snapshot("4", squashed),
        ],
    );

    assert!(matches!(bits.1, Some(BitDoubt::Untold(_))), "{bits:?}");
}

/// No set is left of the enum before, though the script may have made its type.
#[test]
fn a_label_gets_no_bit_after_those_of_an_enum_no_column_is_left_of() {
    static LATE_SAID: CustomType = LISTED_LATE.with_bits(&[5, 0, 1]);
    static LATE_SAID_SET: CustomType = CustomType::set(&LATE_SAID);

    let before = || Plan::new().create_table(watched(&LATE_SAID_SET));
    let clear = || unread().drop_table(TableRef::new("orders"));
    let after = || Plan::new().create_table(watched(&CREATED_BY_APP_SET));
    let bits = followed_bits(
        Engine::Postgres,
        &[
            up("1", before, None),
            up("2", clear, None),
            up("3", after, None),
            up("4", add_new, None),
        ],
    );

    assert_eq!(bits, (SAID_BITS.to_owned(), None));
}

/// A snapshot shows no type once a step dropped it, so one that takes its name
/// afterwards is another one.
#[test]
fn a_snapshot_does_not_hide_that_the_type_was_dropped() {
    let created = || {
        Plan::new()
            .create_type(&SAID)
            .create_table(watched(&SAID_SET))
    };
    let bits = followed_bits(
        Engine::Postgres,
        &[
            up("1", created, None),
            up("2", drop_status, None),
            snapshot("2", watch_said),
            up("3", make, None),
        ],
    );

    assert_eq!(bits.1, contradicted("done"));
}

/// The bit of a label that is only to come is one no snapshot of a database
/// shows.
#[test]
fn a_snapshot_keeps_the_bit_of_a_label_that_is_to_come() {
    let ahead = || {
        Plan::new()
            .create_type(&CREATED)
            .create_table(watched(&SPARSE_SET))
    };
    let squashed = || {
        Plan::new()
            .create_type(&CREATED)
            .create_table(watched(&CREATED_SET))
    };
    let bits = followed_bits(
        Engine::Postgres,
        &[
            up("1", ahead, None),
            snapshot("1", squashed),
            up("2", add_new, None),
        ],
    );

    assert_eq!(bits, ("new=5 open=0 done=1".to_owned(), None));
}

/// The snapshot shows that `late` isn't there, but not whether it was when
/// `new` was added.
#[test]
fn a_snapshot_does_not_settle_the_order_of_labels_it_lacks() {
    let sets = || {
        Plan::new()
            .create_table(typed("orders", &CREATED_BY_APP, &CREATED_BY_APP_SET))
            .create_table(typed("invoices", &LISTED_LATE, &LISTED_LATE_SET))
    };
    let squashed = || {
        Plan::new()
            .create_type(&LATER)
            .create_table(typed("orders", &LATER, &LATER_SET))
            .create_table(typed("invoices", &LATER, &LATER_SET))
    };

    for engine in [Engine::Postgres, Engine::Sqlite] {
        let bits = followed_bits(
            engine,
            &[
                up("1", unread, None),
                up("2", sets, None),
                up("3", add_new, None),
                snapshot("3", squashed),
            ],
        );

        assert_eq!(bits.1, untold("new"), "{engine:?}");
    }
}
