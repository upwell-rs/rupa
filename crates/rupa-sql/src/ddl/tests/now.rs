//! The default of now, and the raw current time SQLite refuses.

use super::*;

const DATES_AND_TIMES: [(ColumnType, [&str; 3]); 4] = [
    (
        ColumnType::TimestampTz,
        [
            "TIMESTAMPTZ NOT NULL DEFAULT (now())",
            "DATETIME(6) NOT NULL DEFAULT (utc_timestamp(6))",
            "TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000Z', 'now'))",
        ],
    ),
    (
        ColumnType::Timestamp,
        [
            "TIMESTAMP NOT NULL DEFAULT (now() AT TIME ZONE 'UTC')",
            "DATETIME(6) NOT NULL DEFAULT (utc_timestamp(6))",
            "TEXT NOT NULL DEFAULT (strftime('%Y-%m-%dT%H:%M:%f000', 'now'))",
        ],
    ),
    (
        ColumnType::Date,
        [
            "DATE NOT NULL DEFAULT ((now() AT TIME ZONE 'UTC')::date)",
            "DATE NOT NULL DEFAULT (utc_date())",
            "TEXT NOT NULL DEFAULT (date('now'))",
        ],
    ),
    (
        ColumnType::Time,
        [
            "TIME NOT NULL DEFAULT ((now() AT TIME ZONE 'UTC')::time)",
            "TIME(6) NOT NULL DEFAULT (utc_time(6))",
            "TEXT NOT NULL DEFAULT (strftime('%H:%M:%f000', 'now'))",
        ],
    ),
];

fn now(ty: ColumnType) -> ColumnDef {
    ColumnDef::new("c", ty).default(ColumnDefault::Now)
}

fn created(column: ColumnDef) -> SchemaOp {
    SchemaOp::CreateTable(Table::at(NOTES).column(column))
}

fn added(column: ColumnDef) -> SchemaOp {
    SchemaOp::AddColumn {
        table: NOTES,
        column,
    }
}

#[test]
fn now_is_utc_in_the_form_values_are_bound_in() {
    for (ty, expected) in DATES_AND_TIMES {
        for (sql, expected) in ok(&created(now(ty))).iter().zip(expected) {
            assert!(sql.ends_with(&format!(" {expected})")), "{ty:?}: {sql}");
        }
    }
}

#[test]
fn now_is_refused_on_a_column_without_a_date_or_time() {
    let types = [
        ColumnType::BigInt,
        ColumnType::Text,
        ColumnType::VarChar(32),
        ColumnType::Json,
    ];

    for ty in types {
        for op in [created(now(ty)), added(now(ty))] {
            for error in schema_errors(all(&op)) {
                assert_eq!(error, SchemaError::NowDefault { column: "c", ty });
            }
        }
    }
}

#[test]
fn sqlite_cannot_add_a_column_that_defaults_to_now() {
    for (ty, _) in DATES_AND_TIMES {
        for column in [now(ty), now(ty).nullable()] {
            let [postgres, mysql, sqlite] = all(&added(column));

            assert!(postgres.is_ok() && mysql.is_ok(), "{ty:?}");
            assert!(
                matches!(
                    schema_error(sqlite),
                    SchemaError::AddColumn { column: "c", dialect: DialectId::Sqlite, reason }
                        if reason.contains("constant")
                ),
                "{ty:?}"
            );
        }
    }
}

const CURRENT_TIMESTAMP: [&str; 5] = [
    "CURRENT_TIMESTAMP",
    "current_timestamp",
    "(CURRENT_TIMESTAMP)",
    " Current_Timestamp\n",
    "( (\tcurrent_TIMESTAMP ) )",
];

const CURRENT_TIME: [&str; 3] = ["CURRENT_TIME", "current_time", " ( Current_Time ) "];

const CURRENT_DATE: [&str; 3] = ["CURRENT_DATE", "current_date", " ( Current_Date ) "];

/// The keywords of the current time whose text doesn't fit a type on SQLite.
/// Only `CURRENT_DATE` on a date fits.
const RAW: [(ColumnType, &[&[&str]]); 4] = [
    (
        ColumnType::TimestampTz,
        &[&CURRENT_TIMESTAMP, &CURRENT_TIME, &CURRENT_DATE],
    ),
    (
        ColumnType::Timestamp,
        &[&CURRENT_TIMESTAMP, &CURRENT_TIME, &CURRENT_DATE],
    ),
    (ColumnType::Date, &[&CURRENT_TIMESTAMP, &CURRENT_TIME]),
    (
        ColumnType::Time,
        &[&CURRENT_TIMESTAMP, &CURRENT_TIME, &CURRENT_DATE],
    ),
];

/// Every spelling in [`RAW`] with its type.
fn raw() -> impl Iterator<Item = (ColumnType, &'static str)> {
    RAW.into_iter().flat_map(|(ty, keywords)| {
        keywords
            .iter()
            .copied()
            .flatten()
            .map(move |sql| (ty, *sql))
    })
}

#[test]
fn sqlite_refuses_the_raw_current_time() {
    for (ty, sql) in raw() {
        let column = ColumnDef::new("c", ty).default(ColumnDefault::Sql(sql));

        for op in [created(column.clone()), added(column.nullable())] {
            let [postgres, mysql, sqlite] = all(&op);

            assert!(postgres.is_ok() && mysql.is_ok(), "{ty:?}: {sql:?}");
            assert_eq!(
                schema_error(sqlite),
                SchemaError::RawNowDefault {
                    column: "c",
                    sql,
                    dialect: DialectId::Sqlite,
                },
                "{ty:?}"
            );
        }
    }
}

#[test]
fn sqlite_takes_the_raw_current_date_on_a_date() {
    for sql in CURRENT_DATE {
        ok(&created(
            ColumnDef::new("c", ColumnType::Date).default(ColumnDefault::Sql(sql)),
        ));
    }
}

#[test]
fn the_refusal_names_the_column_and_both_ways_out() {
    let raw = ColumnDef::new("created_at", ColumnType::TimestampTz)
        .default(ColumnDefault::Sql("CURRENT_TIMESTAMP"));
    let [_, _, sqlite] = all(&created(raw));
    let message = schema_error(sqlite).to_string();

    for part in ["`created_at`", "`default = now`", "`default = verbatim("] {
        assert!(message.contains(part), "{part}: {message}");
    }
}

#[test]
fn sqlite_takes_other_sql_around_the_current_time() {
    let taken = [
        (ColumnType::Text, "CURRENT_TIMESTAMP"),
        (ColumnType::TimestampTz, "CURRENT_TIMESTAMP || 'Z'"),
        (ColumnType::TimestampTz, "datetime(CURRENT_TIMESTAMP)"),
        (ColumnType::Timestamp, "'CURRENT_TIMESTAMP'"),
        (ColumnType::Timestamp, "strftime('%Y', 'now')"),
        (ColumnType::Timestamp, ""),
        (ColumnType::Timestamp, "()"),
    ];

    for (ty, sql) in taken {
        ok(&created(
            ColumnDef::new("c", ty).default(ColumnDefault::Sql(sql)),
        ));
    }
}

#[test]
fn verbatim_is_the_same_sql_and_never_refused() {
    for (ty, sql) in raw() {
        let of = |default| created(ColumnDef::new("c", ty).default(default));
        let verbatim = ok(&of(ColumnDefault::Verbatim(sql)));
        let [postgres, mysql, _] = all(&of(ColumnDefault::Sql(sql)));

        assert_eq!(verbatim[0], postgres.expect("PostgreSQL takes it"));
        assert_eq!(verbatim[1], mysql.expect("MySQL takes it"));
        assert!(
            verbatim[2].ends_with(&format!(" TEXT NOT NULL DEFAULT ({sql}))")),
            "{}",
            verbatim[2]
        );
    }
}
