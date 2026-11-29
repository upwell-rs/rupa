use rupa::migrate::{Error, Planned, RunError, ValidationError};
use rupa::prelude::*;
use rupa::sql::{RenderError, SchemaError};
use rupa::{Decimal, DialectId, insert, select};

use super::support::{dialect, planned};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{
    LedgerLine, NewLedgerLine, Plans, create_ledger_balances_table, create_ledger_lines_table,
};

/// A table declared from `Decimal<P, S>` fields applies on every dialect, and
/// its values round-trip exactly: scale, sign and the largest magnitudes.
pub(super) fn case_decimal_columns_apply_and_round_trip_on_every_dialect<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), create_ledger_lines_table))];
    let line = |amount: &str, rate: Option<&str>| NewLedgerLine {
        amount: amount.parse().expect("fits NUMERIC(12,2)"),
        rate: rate.map(|r| r.parse().expect("fits NUMERIC(18,18)")),
    };
    let rows = [
        line("1.5", Some("0.000000000000000001")),
        line("-9999999999.99", Some("0.999999999999999999")),
        line("9999999999.99", None),
    ];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("decimal columns apply");

    let session = h.connect();
    let inserted = wait!(
        h,
        insert::<LedgerLine>()
            .values(&rows)
            .affected()
            .execute(&session)
    )
    .expect("decimals bind");
    let found = wait!(
        h,
        select::<LedgerLine>()
            .filter(LedgerLine::AMOUNT.lt("0".parse::<Decimal<12, 2>>().expect("fits")))
            .all()
            .execute(&session)
    )
    .expect("decimals filter and decode");
    let all = wait!(
        h,
        select::<LedgerLine>()
            .order_by(LedgerLine::AMOUNT.desc())
            .all()
            .execute(&session)
    )
    .expect("decimals order");

    assert_eq!(inserted, 3);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0].amount.to_string(), "-9999999999.99");
    assert_eq!(
        found[0].rate.map(|r| r.to_string()).as_deref(),
        Some("0.999999999999999999")
    );
    assert_eq!(
        all.iter().map(|l| l.amount.to_string()).collect::<Vec<_>>(),
        ["9999999999.99", "1.50", "-9999999999.99"]
    );
}

/// A decimal wider than SQLite's 64-bit scaled integer applies on PostgreSQL
/// and MySQL. SQLite refuses it at preflight, before anything is created.
pub(super) fn case_a_decimal_too_wide_for_sqlite_fails_typed_before_acquisition<H: Harness>(
    h: &mut H,
) {
    let entries = [Planned(Plans(
        planned::<H>("1"),
        create_ledger_balances_table,
    ))];
    let result = wait!(h, h.connect().apply(&catalog(&entries)));

    if dialect(h) != DialectId::Sqlite {
        result.expect("a 28-digit decimal on PostgreSQL and MySQL");

        assert_eq!(h.count("SELECT count(*) FROM ledger_balances"), 0);

        return;
    }

    assert!(
        matches!(
            result,
            Err(RunError::Infrastructure {
                source: Error::Validation(ValidationError::Schema(ref error)),
                ..
            }) if matches!(
                **error,
                RenderError::Schema(ref schema) if matches!(
                    **schema,
                    SchemaError::DecimalPrecision {
                        column: "total",
                        precision: 28,
                        scale: 10,
                        max: 18,
                        ..
                    }
                )
            )
        ),
        "{result:?}"
    );
    assert!(!h.table_exists("_rupa_migrations"));
    assert!(!h.table_exists("ledger_balances"));
}
