//! The bits of an enum that takes a name only columns used.

use super::*;

/// [`CREATED`] by another name.
static OTHER_CREATED: CustomType = other(&["open", "done"]);

/// Two sets of rows with the same labels, and other bits for them.
#[test]
fn a_type_that_takes_a_name_only_columns_used_contradicts_their_sets() {
    let created = || {
        watch_said()
            .create_type(&OTHER)
            .create_table(Table::named("invoices").column(seen(&OTHER_SET)))
    };
    let rename = || Plan::new().rename_type(OTHER_REF, TypeKind::Enum, "status");

    for engine in [Engine::Postgres, Engine::Sqlite] {
        assert_eq!(
            declared_doubt(engine, &[created, rename]),
            contradicted("done"),
            "{engine:?}"
        );
    }
}

/// The step that adds `new` gives it the bit 2, which `done` has in the sets.
#[test]
fn a_type_with_an_added_label_contradicts_the_sets_whose_name_it_takes() {
    let created = || {
        Plan::new()
            .create_table(watched(&MOVED_SET))
            .create_type(&OTHER_CREATED)
    };
    let add = || {
        Plan::new().alter_type(
            OTHER_REF,
            TypeChange::AddValue {
                value: "new",
                position: ValuePosition::Before("open"),
            },
        )
    };
    let rename = || Plan::new().rename_type(OTHER_REF, TypeKind::Enum, "status");

    for engine in [Engine::Postgres, Engine::Sqlite] {
        assert_eq!(
            declared_doubt(engine, &[created, add, rename]),
            contradicted("new"),
            "{engine:?}"
        );
    }
}

/// The script made `other`, so nothing tells the bits its rows have until the
/// application does. The sets that were there keep theirs.
#[test]
fn a_type_no_one_knows_of_contradicts_the_sets_whose_name_it_takes() {
    let rename = || Plan::new().rename_type(OTHER_REF, TypeKind::Enum, "status");
    let say = || Plan::new().create_table(typed("invoices", &SAID, &SAID_SET));
    let say_other = || Plan::new().create_table(typed("invoices", &MOVED, &MOVED_SET));

    for engine in [Engine::Postgres, Engine::Sqlite] {
        let after = |plan| {
            followed_bits(
                engine,
                &[
                    up("1", watch_said, None),
                    up("2", unread, None),
                    up("3", rename, None),
                    up("4", plan, None),
                ],
            )
        };

        assert_eq!(after(unread).1, contradicted("done"), "{engine:?}");
        assert_eq!(after(say_other).1, contradicted("done"), "{engine:?}");
        assert_eq!(after(say), (SAID_BITS.to_owned(), None), "{engine:?}");
    }
}
