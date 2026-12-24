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
