use std::time::SystemTime;

use chrono::{DateTime, TimeDelta, Timelike as _, Utc};
use rupa::migrate::Planned;
use rupa::prelude::*;
use rupa::sql::SchemaError;
use rupa::{DialectId, insert, raw, select};

use super::support::{dialect, planned, schema_refusal};
use super::{Harness, Session as _, catalog};
use crate::migrations::fixture::{Plans, Stamp, Visit, create_stamps, create_visits, date_visits};

/// How many rows of `$entity` match `$filter`.
macro_rules! found {
    ($h:expr, $session:expr, $entity:ty, $filter:expr) => {
        wait!(
            $h,
            select::<$entity>().filter($filter).all().execute($session)
        )
        .expect("a date or time binds")
        .len()
    };
}

/// The time of the test's clock.
fn now() -> DateTime<Utc> {
    SystemTime::now().into()
}

/// A connection whose time zone, where the engine has one, is twelve hours
/// from UTC, to the side on which its date is another one now.
fn away<H: Harness>(h: &H) -> H::Session {
    let session = h.connect();
    let behind = now().hour() < 12;
    let zone = match (dialect(h), behind) {
        (DialectId::Postgres, true) => "SET TIME ZONE INTERVAL '-12:00' HOUR TO MINUTE",
        (DialectId::Postgres, false) => "SET TIME ZONE INTERVAL '+12:00' HOUR TO MINUTE",
        (DialectId::MySql, true) => "SET time_zone = '-12:00'",
        (DialectId::MySql, false) => "SET time_zone = '+12:00'",
        _ => return session,
    };

    wait!(h, raw().sql(zone).affected().execute(&session)).expect("a time zone");

    session
}

/// A row dated by its defaults compares with bound values as one rupa wrote
/// does, and is in UTC whatever the session's time zone is. Equality only
/// finds a text stored in the very format values are bound in. The bounds of
/// the time of day are an hour away too, which can be on another day.
pub(super) fn case_a_default_of_now_compares_with_bound_values<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), create_stamps))];
    let hour = TimeDelta::hours(1);
    let epoch = DateTime::UNIX_EPOCH;
    let blank = Stamp {
        id: 1,
        at: epoch,
        local: epoch.naive_utc(),
        day: epoch.date_naive(),
        clock: epoch.time(),
        seen: None,
    };

    wait!(h, away(h).apply(&catalog(&entries))).expect("defaults of now apply");

    let session = away(h);
    let from = now() - hour;

    wait!(
        h,
        insert::<Stamp>().value(&blank).affected().execute(&session)
    )
    .expect("the defaults date the row");

    let to = now() + hour;
    let row = wait!(h, select::<Stamp>().all().execute(&session))
        .expect("the defaults decode")
        .pop()
        .expect("one row");
    let (after, before) = (Stamp::CLOCK.gt(from.time()), Stamp::CLOCK.lt(to.time()));
    let clock = if from.time() < to.time() {
        after.and(before)
    } else {
        after.or(before)
    };
    let matching = [
        ("at >", found!(h, &session, Stamp, Stamp::AT.gt(from))),
        ("at <", found!(h, &session, Stamp, Stamp::AT.lt(to))),
        ("at =", found!(h, &session, Stamp, Stamp::AT.eq(row.at))),
        ("seen >", found!(h, &session, Stamp, Stamp::SEEN.gt(from))),
        ("seen <", found!(h, &session, Stamp, Stamp::SEEN.lt(to))),
        (
            "local >",
            found!(h, &session, Stamp, Stamp::LOCAL.gt(from.naive_utc())),
        ),
        (
            "local <",
            found!(h, &session, Stamp, Stamp::LOCAL.lt(to.naive_utc())),
        ),
        (
            "local =",
            found!(h, &session, Stamp, Stamp::LOCAL.eq(row.local)),
        ),
        (
            "day >=",
            found!(h, &session, Stamp, Stamp::DAY.ge(from.date_naive())),
        ),
        (
            "day <=",
            found!(h, &session, Stamp, Stamp::DAY.le(to.date_naive())),
        ),
        ("day =", found!(h, &session, Stamp, Stamp::DAY.eq(row.day))),
        ("clock within the hour", found!(h, &session, Stamp, clock)),
        (
            "clock =",
            found!(h, &session, Stamp, Stamp::CLOCK.eq(row.clock)),
        ),
    ];
    let missed: Vec<&str> = matching
        .iter()
        .filter(|(_, rows)| *rows != 1)
        .map(|(filter, _)| *filter)
        .collect();

    assert_eq!(missed, [""; 0], "{row:?} is not found by these filters");
    assert_eq!(row.local, row.at.naive_utc(), "a timestamp is in UTC");
    assert_eq!(row.day, row.at.date_naive(), "a date is in UTC");
    assert_eq!(row.clock, row.at.time(), "a time is in UTC");
    assert_eq!(row.seen, Some(row.at), "a nullable column has the default");
}

/// A column that defaults to now dates the rows its table has. SQLite can't
/// add one, which preflight says before anything is sent.
pub(super) fn case_a_default_of_now_is_added_or_fails_typed_before_acquisition<H: Harness>(
    h: &mut H,
) {
    let entries = [
        Planned(Plans(planned::<H>("1"), create_visits)),
        Planned(Plans(planned::<H>("2"), date_visits)),
    ];
    let hour = TimeDelta::hours(1);
    let from = now() - hour;
    let result = wait!(h, away(h).apply(&catalog(&entries)));

    if dialect(h) == DialectId::Sqlite {
        let refusal = schema_refusal(result);

        assert!(
            matches!(refusal, SchemaError::AddColumn { column: "at", .. }),
            "{refusal:?}"
        );
        assert!(!h.table_exists("visits"));

        return;
    }

    result.expect("a column that defaults to now is added");

    let session = away(h);

    assert_eq!(found!(h, &session, Visit, Visit::AT.gt(from)), 1);
    assert_eq!(found!(h, &session, Visit, Visit::AT.lt(now() + hour)), 1);
}
