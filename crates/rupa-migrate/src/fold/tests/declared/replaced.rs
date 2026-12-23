//! The bits of sets that outlive their enum, or whose labels a step and an
//! enum of the application tell of in turn.

use std::collections::BTreeSet;

use super::*;

/// The labels of [`LATER`] in the order they were added.
static ADDED: CustomType = status(&["open", "done", "new"]);

static STARTED: CustomType = status(&["started", "done"]);

/// [`CREATED`] by another name.
static OTHER: CustomType = CustomType::enumeration(&["new", "open", "done"]).named(TypeName::new(
    None,
    "other",
    r#""other""#,
));

/// A table of a set of [`CREATED`] alone, which PostgreSQL keeps when the type
/// is dropped.
fn watch() -> Plan {
    Plan::new()
        .create_type(&CREATED)
        .create_table(watched(&CREATED_SET))
}

fn watched(set: &'static CustomType) -> Table {
    Table::named("orders").column(ColumnDef::new("seen", ColumnType::Custom(set)))
}

fn drop_status() -> Plan {
    Plan::new().drop_type(STATUS, TypeKind::Enum)
}

fn contradicted(label: &str) -> Option<BitDoubt> {
    Some(BitDoubt::Contradicted(label.to_owned()))
}

/// The bits of the one enum `plans` declare on PostgreSQL.
fn on_postgres(
    plans: &[fn() -> Plan],
    squashed: Option<fn() -> Plan>,
) -> (String, Option<BitDoubt>) {
    let enums = declared(Engine::Postgres, plans, squashed);

    assert_eq!(enums.len(), 1, "{enums:?}");

    bits(&enums[0])
}

#[test]
fn an_enum_that_takes_the_name_of_a_dropped_one_contradicts_its_sets() {
    let moved: fn() -> Plan = || drop_status().create_type(&LATER);
    let gone = || drop_status().create_type(&STARTED);
    let renamed = || {
        drop_status().create_type(&OTHER).rename_type(
            TypeRef::named("other"),
            TypeKind::Enum,
            "status",
        )
    };

    for plan in [moved, renamed] {
        assert_eq!(
            on_postgres(&[watch, plan], None),
            ("new=0 open=1 done=2".to_owned(), contradicted("done"))
        );
    }

    assert_eq!(on_postgres(&[watch, gone], None).1, contradicted("open"));
}

#[test]
fn an_enum_that_takes_the_name_of_a_dropped_one_may_have_its_bits() {
    let same: fn() -> Plan = || drop_status().create_type(&CREATED);
    let said = || drop_status().create_type(&SAID);
    let longer = || drop_status().create_type(&ADDED);

    assert_eq!(
        on_postgres(&[watch, same, start], None),
        ("started=0 done=1".to_owned(), None)
    );
    assert_eq!(
        on_postgres(&[watch, said], None),
        ("new=2 open=0 done=1".to_owned(), None)
    );
    assert_eq!(
        on_postgres(&[watch, longer], None),
        ("open=0 done=1 new=2".to_owned(), None)
    );
}

/// The script may have added a label to the dropped enum, whose bit a new label
/// of the other one has now.
#[test]
fn a_new_label_is_in_doubt_where_the_dropped_enum_may_have_had_more() {
    let unread = || Plan::new().sql(OPAQUE);
    let same = || drop_status().create_type(&CREATED);
    let said = || drop_status().create_type(&SAID);
    let doubt = |last| {
        let migrations = [
            up("1", watch, None),
            up("2", unread, None),
            up("3", last, None),
        ];
        let enums = Folder::followed_enums(Engine::Postgres, &catalog(&migrations));

        assert_eq!(enums.len(), 1, "{enums:?}");

        bits(&enums[0]).1
    };

    assert_eq!(doubt(same), None);
    assert_eq!(doubt(said), Some(BitDoubt::Untold("new".to_owned())));
}

#[test]
fn an_enum_no_column_is_left_of_starts_anew() {
    let clear = || {
        Plan::new()
            .drop_table(TableRef::new("orders"))
            .drop_type(STATUS, TypeKind::Enum)
    };
    let again = || {
        Plan::new()
            .create_type(&LATER)
            .create_table(watched(&LATER_SET))
    };

    assert_eq!(
        declared_bits(&[watch, clear, again], None),
        ("new=0 open=1 done=2".to_owned(), None)
    );
}

/// The enum of a snapshot may say the bits the sets have, but not other ones.
#[test]
fn a_snapshot_settles_no_contradiction() {
    static MOVED_SET: CustomType = CustomType::set(&MOVED);

    let moved = || drop_status().create_type(&LATER);
    let same = || {
        Plan::new()
            .create_type(&SAID)
            .create_table(watched(&SAID_SET))
    };
    let other = || {
        Plan::new()
            .create_type(&MOVED)
            .create_table(watched(&MOVED_SET))
    };

    assert_eq!(on_postgres(&[watch, moved], Some(same)).1, None);
    assert_eq!(
        on_postgres(&[watch, moved], Some(other)).1,
        contradicted("done")
    );
}

/// SQLite has no type to drop: its column lets go of the enum.
#[test]
fn a_dropped_enum_leaves_sqlite_columns_their_bits() {
    let mut folder = Folder::new(Engine::Sqlite);
    let create = Plan::new()
        .create_type(&SAID)
        .create_table(watched(&LATER_SET));

    folder.plan("1", &create).expect("the plan folds");
    folder.plan("2", &drop_status()).expect("the plan folds");

    let sets = folder.unnamed_sets();

    assert_eq!(folder.declared_enums(), []);
    assert_eq!(sets.len(), 1);
    assert_eq!(
        (sets[0].bits.as_slice(), &sets[0].doubt),
        (&[2, 0, 1][..], &None)
    );
}

/// The application's enum may have a label before the step that adds it.
#[test]
fn a_label_an_enum_only_lists_has_the_bit_its_step_gives_it() {
    static LISTED: CustomType = status(&["late", "new", "open", "done"]);
    static LISTED_SET: CustomType = CustomType::set(&LISTED);
    static STARTED_SET: CustomType = CustomType::set(&STARTED);

    let listed = || Plan::new().create_table(typed("invoices", &LISTED, &LISTED_SET));
    let add_late = || {
        Plan::new().alter_type(
            STATUS,
            TypeChange::AddValue {
                value: "late",
                position: ValuePosition::Before("new"),
            },
        )
    };
    let started = || Plan::new().create_table(typed("invoices", &STARTED, &STARTED_SET));

    assert_eq!(
        on_postgres(&[create, listed, add_new, add_late], None),
        ("late=3 new=2 open=0 done=1".to_owned(), None)
    );
    assert_eq!(
        on_postgres(&[create, started, start], None),
        ("started=0 done=1".to_owned(), None)
    );
}

#[test]
fn a_set_of_an_enum_without_a_name_keeps_its_bits_over_a_snapshot() {
    static LISTED: CustomType = CustomType::enumeration(&["new", "open"]);
    static LISTED_SET: CustomType = CustomType::set(&LISTED);
    static SAID: CustomType = LISTED.with_bits(&[1, 0]);
    static SAID_SET: CustomType = CustomType::set(&SAID);
    static MOVED: CustomType = LISTED.with_bits(&[0, 1]);
    static MOVED_SET: CustomType = CustomType::set(&MOVED);

    let covered = Plan::new().create_table(watched(&SAID_SET));

    for (set, expected) in [
        (&LISTED_SET, (vec![1, 0], None)),
        (&MOVED_SET, (vec![0, 1], contradicted("open"))),
    ] {
        let snapshot = Plan::new().create_table(watched(set));
        let mut folder = Folder::new(Engine::Sqlite);

        folder.plan("1", &snapshot).expect("the snapshot folds");
        folder.cover(Some(&snapshot), [("1", CoveredBody::Plan(&covered))]);

        let sets = folder.unnamed_sets();

        assert_eq!(sets.len(), 1);
        assert_eq!((sets[0].bits.clone(), sets[0].doubt.clone()), expected);
    }
}

/// What happens to the enum `status` while a column holds sets of it.
#[derive(Debug, Clone, Copy)]
enum Change {
    AddFirst,
    RenameFirst,
    /// Another enum of the same labels in reverse takes its name.
    Reverse,
    /// The same, but it says the bits the labels had.
    ReverseSaying,
}

impl Change {
    const ALL: [Self; 4] = [
        Self::AddFirst,
        Self::RenameFirst,
        Self::Reverse,
        Self::ReverseSaying,
    ];
}

/// The labels of the enum with their bits, and every pair of them that rows
/// were written with.
struct Rows {
    labels: Vec<(&'static str, u32)>,
    written: BTreeSet<(&'static str, u32)>,
}

impl Rows {
    /// Makes `change`, in which `name` is a new label, and writes rows.
    fn change(&mut self, change: Change, name: &'static str) -> Plan {
        let first = self.labels[0].0;
        let plan = match change {
            Change::AddFirst => {
                let next = self.labels.iter().map(|own| own.1 + 1).max();

                self.labels.insert(0, (name, next.expect("a label")));

                Plan::new().alter_type(
                    STATUS,
                    TypeChange::AddValue {
                        value: name,
                        position: ValuePosition::Before(first),
                    },
                )
            }
            Change::RenameFirst => {
                self.labels[0].0 = name;
                self.written = std::mem::take(&mut self.written)
                    .into_iter()
                    .map(|(label, bit)| (if label == first { name } else { label }, bit))
                    .collect();

                Plan::new().alter_type(
                    STATUS,
                    TypeChange::RenameValue {
                        from: first,
                        to: name,
                    },
                )
            }
            Change::Reverse => {
                self.labels.reverse();
                (0..)
                    .zip(&mut self.labels)
                    .for_each(|(bit, own)| own.1 = bit);

                drop_status().create_type(self.leaked(false))
            }
            Change::ReverseSaying => {
                self.labels.reverse();

                drop_status().create_type(self.leaked(true))
            }
        };

        self.written.extend(&self.labels);

        plan
    }

    /// The enum, which says its bits if it is `saying`.
    fn leaked(&self, saying: bool) -> &'static CustomType {
        let labels: Vec<_> = self.labels.iter().map(|own| own.0).collect();
        let bits: Vec<_> = self.labels.iter().map(|own| i64::from(own.1)).collect();
        let ty = status(labels.leak());

        Box::leak(Box::new(if saying {
            ty.with_bits(bits.leak())
        } else {
            ty
        }))
    }
}

/// After any four changes, the bits are those every row was written with, or
/// they are in doubt; and they are in doubt only if no bits fit every row.
#[test]
fn no_row_is_read_as_other_labels_in_silence() {
    for index in 0..Change::ALL.len().pow(4) {
        let changes = [1, 4, 16, 64].map(|place| Change::ALL[index / place % 4]);
        let mut folder = Folder::new(Engine::Postgres);
        let mut rows = Rows {
            labels: vec![("open", 0), ("done", 1)],
            written: BTreeSet::from([("open", 0), ("done", 1)]),
        };

        folder.plan("a plan", &watch()).expect("the plan folds");

        for (change, name) in changes.into_iter().zip(["a", "b", "c", "d"]) {
            folder
                .plan("a plan", &rows.change(change, name))
                .expect("the plan folds");
        }

        let own = &folder.declared_enums()[0];
        let right = rows.written.iter().all(|&(name, bit)| {
            own.labels
                .iter()
                .any(|label| label.name == name && label.bit == bit)
        });

        assert_eq!(own.doubt.is_none(), right, "{changes:?}: {own:?}");
    }
}
