use rupa::migrate::Planned;
use rupa::{DialectId, Execute as _, VarChar, get, insert, raw, select};

use super::support::{dialect, planned};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{Plans, Shelf, Slot, create_shelves};

fn part(s: &str) -> VarChar<32> {
    VarChar::new(s).expect("a short part")
}

fn shelf(stack: &str, key: &str) -> Shelf {
    Shelf {
        stack: part(stack),
        key: part(key),
        label: format!("{stack}/{key}"),
    }
}

fn slot(id: i64, stack: &str, key: &str) -> Slot {
    Slot {
        id,
        shelf_stack: part(stack),
        shelf_key: part(key),
    }
}

/// Inserts one row on a session, and whether the database accepted it: a
/// macro, as the sync mode's `wait!` leaves the harness unused.
macro_rules! add {
    ($h:expr, $session:expr, $row:expr) => {
        wait!(
            $h,
            insert()
                .values(std::slice::from_ref($row))
                .affected()
                .execute($session)
        )
        .is_ok()
    };
}

/// Typed tables with a composite primary key and a composite foreign key
/// onto it apply on every dialect: the key is unique as a whole, a row is
/// found by its whole key, the foreign key refuses an orphan, and the
/// declared relation joins on every part.
pub(super) fn case_composite_keys_apply_and_enforce_on_every_dialect<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), create_shelves))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("composite keys apply on every dialect");

    let session = h.connect();

    if dialect(h) == DialectId::Sqlite {
        wait!(
            h,
            raw()
                .sql("PRAGMA foreign_keys = ON")
                .execute::<u64>()
                .execute(&session)
        )
        .expect("SQLite enforces foreign keys per connection");
    }

    assert!(h.table_exists("shelves") && h.table_exists("slots"));
    assert!(add!(h, &session, &shelf("main", "a")));
    assert!(add!(h, &session, &shelf("dev", "a")), "one shared part");
    assert!(!add!(h, &session, &shelf("main", "a")), "the whole key");
    assert!(add!(h, &session, &slot(1, "main", "a")));
    assert!(
        !add!(h, &session, &slot(2, "main", "b")),
        "the composite foreign key refuses a key no shelf has"
    );
    assert!(
        !add!(h, &session, &slot(3, "ops", "a")),
        "each part is someone's, the pair is no one's"
    );

    let found = wait!(h, get::<Shelf>(&("dev", "a")).execute(&session)).expect("get");
    let joined = wait!(
        h,
        select::<Slot>()
            .join::<Shelf>()
            .inner_via(Slot::shelf())
            .all()
            .execute(&session)
    )
    .expect("join on the composite relation");

    assert_eq!(found, Some(shelf("dev", "a")));
    assert_eq!(joined, [(slot(1, "main", "a"), shelf("main", "a"))]);
}
