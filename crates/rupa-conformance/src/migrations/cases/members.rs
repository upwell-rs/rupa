use rupa::migrate::Planned;
use rupa::{Execute as _, VarChar, insert};

use super::support::planned;
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{
    Member, NewMember, Plans, create_members_with_unique_cast_display,
    create_members_with_unique_lower_nick,
};

/// Inserts one member on its own connection, and whether the database
/// accepted it.
fn join<H: Harness>(h: &H, nick: &str, display: &str) -> bool {
    let session = h.connect();
    let row = NewMember {
        nick: VarChar::new(nick).expect("a short nickname"),
        display: display.to_owned(),
    };

    wait!(
        h,
        insert::<Member>()
            .values(&[row])
            .affected()
            .execute(&session)
    )
    .is_ok()
}

fn members<H: Harness>(h: &H) -> i64 {
    h.count("SELECT count(*) FROM members")
}

/// Applies the single planned migration `plan` on a fresh target.
fn apply<H: Harness>(h: &H, plan: fn() -> rupa::migrate::Plan) {
    let entries = [Planned(Plans(planned::<H>("1"), plan))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("the index applies");
}

/// `lower` keeps a `VarChar<64>` nickname bounded, so a unique index over it
/// builds on MySQL too, and nicknames differing only in case collide on
/// every engine.
pub(super) fn case_a_unique_lower_of_bounded_text_enforces_on_every_engine<H: Harness>(h: &mut H) {
    apply(h, create_members_with_unique_lower_nick);

    assert!(join(h, "Ada", "Ada Lovelace"));
    assert!(
        !join(h, "ADA", "Ada Byron"),
        "nicknames differing only in case collide under lower(nick)"
    );
    assert!(join(h, "Grace", "Grace Hopper"));
    assert_eq!(members(h), 2);
}

/// A cast to `VarChar<8>` bounds an unbounded display name, so a unique
/// index over it builds on every engine. It keeps the first eight
/// characters everywhere: names differing only in case collide, and so do
/// names sharing their first eight characters, while shorter distinct names
/// do not.
pub(super) fn case_a_unique_bounded_cast_enforces_on_every_engine_by_its_prefix<H: Harness>(
    h: &mut H,
) {
    apply(h, create_members_with_unique_cast_display);

    assert!(join(h, "ada", "Ada"));
    assert!(
        !join(h, "ada2", "ADA"),
        "names differing only in case collide under the cast"
    );
    assert!(join(h, "grace", "Grace Hopper"));
    assert!(
        !join(h, "grace2", "grace hoppe and more"),
        "names sharing their first eight characters collide"
    );
    assert!(join(h, "grace3", "Grace H"));
    assert_eq!(members(h), 3);
}
