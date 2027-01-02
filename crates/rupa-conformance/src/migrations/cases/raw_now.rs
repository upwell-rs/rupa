use chrono::{DateTime, TimeDelta};
use rupa::migrate::Planned;
use rupa::prelude::*;
use rupa::sql::SchemaError;
use rupa::{DialectId, insert};

use super::support::{dialect, now, planned, schema_refusal};
use super::{Harness, Session as _, catalog, versions};
use crate::migrations::fixture::{
    Plans, Reading, create_readings_raw, create_readings_verbatim, repair_readings,
};

/// Inserts reading `$id`, dated by its defaults, and reads it back.
macro_rules! dated {
    ($h:expr, $session:expr, $id:expr) => {{
        let blank = Reading {
            id: $id,
            at: DateTime::UNIX_EPOCH,
            clock: DateTime::UNIX_EPOCH.time(),
        };

        wait!(
            $h,
            insert::<Reading>()
                .values(&blank)
                .affected()
                .execute($session)
        )
        .expect("the defaults date the row");

        rows!($h, $session, Reading, Reading::ID.eq($id))
            .pop()
            .expect("the row")
    }};
}

/// SQLite refuses the raw current time before anything is sent. A database
/// that has it takes the migration with a verbatim default, which has the same
/// checksum, and the repair makes old and new rows compare with bound values.
/// Other engines take the raw one, and the verbatim one in its place.
pub(super) fn case_a_raw_current_time_is_refused_kept_or_repaired<H: Harness>(h: &mut H) {
    let raw = [Planned(Plans(planned::<H>("1"), create_readings_raw))];
    let kept = [
        Planned(Plans(planned::<H>("1"), create_readings_verbatim)),
        Planned(Plans(planned::<H>("2"), repair_readings)),
    ];
    let checksum = |entries| {
        catalog(entries)
            .entries()
            .next()
            .expect("one migration")
            .checksum_for(dialect(h))
    };
    let hour = TimeDelta::hours(1);
    let from = now() - hour;
    let result = wait!(h, h.connect().apply(&catalog(&raw)));

    assert_eq!(checksum(&raw), checksum(&kept[..1]));

    if dialect(h) != DialectId::Sqlite {
        result.expect("the raw current time applies");

        let again = wait!(h, h.connect().apply(&catalog(&kept[..1])));

        assert_eq!(versions(&again.expect("verbatim is no change")), [""; 0]);

        return;
    }

    let refusal = schema_refusal(result);

    assert!(
        matches!(refusal, SchemaError::RawNowDefault { column: "at", .. }),
        "{refusal:?}"
    );
    assert!(!h.table_exists("readings"));

    wait!(h, h.connect().apply(&catalog(&kept[..1]))).expect("verbatim applies");

    let session = h.connect();
    let old = dated!(h, &session, 1);

    assert_eq!(rows!(h, &session, Reading, Reading::AT.eq(old.at)), []);
    assert_eq!(
        rows!(h, &session, Reading, Reading::CLOCK.eq(old.clock)),
        []
    );

    let repaired = wait!(h, h.connect().apply(&catalog(&kept))).expect("the repair applies");
    let new = dated!(h, &session, 2);
    let to = now() + hour;

    let between = Reading::AT.gt(from).and(Reading::AT.lt(to));
    let dated = rows!(h, &session, Reading, between);

    assert_eq!(versions(&repaired), ["2"]);
    assert_eq!(dated, [old, new]);

    for row in dated {
        let same = Reading::AT.eq(row.at).and(Reading::CLOCK.eq(row.clock));

        assert_eq!(rows!(h, &session, Reading, same), [row]);
    }
}
