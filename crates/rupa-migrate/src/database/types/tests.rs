//! Which type each engine's spelling reads as.

use super::*;

/// Checks every spelling of `engine` in `rows` against its type.
fn check(engine: Engine, rows: &[(&[&str], ColumnType)]) {
    for (spellings, ty) in rows {
        for declared in *spellings {
            assert_eq!(
                column_type(engine, declared),
                DatabaseColumnType::Known(*ty),
                "{engine:?} {declared}"
            );
        }
    }
}

fn check_unknown(engine: Engine, spellings: &[&str]) {
    for declared in spellings {
        assert_eq!(
            column_type(engine, declared),
            DatabaseColumnType::Unknown,
            "{engine:?} {declared}"
        );
    }
}

const fn decimal(precision: u8, scale: u8) -> ColumnType {
    ColumnType::Decimal { precision, scale }
}

#[test]
fn postgres_spellings_have_their_types() {
    check(
        Engine::Postgres,
        &[
            (&["boolean", "BOOLEAN"], ColumnType::Bool),
            (&["smallint", "smallserial"], ColumnType::SmallInt),
            (&["integer", "serial"], ColumnType::Int),
            (&["bigint", "bigserial"], ColumnType::BigInt),
            (&["real"], ColumnType::Real),
            (
                &["double precision", "DOUBLE  PRECISION"],
                ColumnType::Double,
            ),
            (&["numeric(10,2)", "NUMERIC(10, 2)"], decimal(10, 2)),
            (&["numeric(28,28)"], decimal(28, 28)),
            (&["numeric(5)"], decimal(5, 0)),
            (&["text", "character varying", "varchar"], ColumnType::Text),
            (
                &["character varying(40)", "VARCHAR(40)"],
                ColumnType::VarChar(40),
            ),
            (&["bytea"], ColumnType::Bytes),
            (&["uuid"], ColumnType::Uuid),
            (&["date"], ColumnType::Date),
            (
                &[
                    "time",
                    "time without time zone",
                    "time(3) without time zone",
                ],
                ColumnType::Time,
            ),
            (
                &[
                    "timestamp without time zone",
                    "timestamp(3) without time zone",
                ],
                ColumnType::Timestamp,
            ),
            (
                &[
                    "timestamptz",
                    "timestamp with time zone",
                    "timestamp(0) with time zone",
                ],
                ColumnType::TimestampTz,
            ),
            (&["jsonb"], ColumnType::Json),
        ],
    );
}

#[test]
fn mysql_spellings_have_their_types() {
    check(
        Engine::MySql,
        &[
            (&["tinyint(1)", "BOOLEAN"], ColumnType::Bool),
            (&["smallint"], ColumnType::SmallInt),
            (&["int"], ColumnType::Int),
            (&["bigint"], ColumnType::BigInt),
            (&["float"], ColumnType::Real),
            (&["double"], ColumnType::Double),
            (&["decimal(10,2)"], decimal(10, 2)),
            (
                &["tinytext", "text", "mediumtext", "longtext"],
                ColumnType::Text,
            ),
            (&["varchar(40)", "char(40)"], ColumnType::VarChar(40)),
            (
                &[
                    "tinyblob",
                    "blob",
                    "mediumblob",
                    "longblob",
                    "varbinary(40)",
                ],
                ColumnType::Bytes,
            ),
            (&["date"], ColumnType::Date),
            (&["time", "time(6)"], ColumnType::Time),
            (&["datetime", "datetime(6)"], ColumnType::Timestamp),
            (&["timestamp", "timestamp(6)"], ColumnType::TimestampTz),
            (&["json"], ColumnType::Json),
        ],
    );
}

#[test]
fn sqlite_spellings_have_their_types() {
    check(
        Engine::Sqlite,
        &[
            (&["BOOLEAN", "boolean"], ColumnType::Bool),
            (&["INTEGER", "INT", "BIGINT"], ColumnType::BigInt),
            (&["REAL", "DOUBLE"], ColumnType::Double),
            (&["TEXT"], ColumnType::Text),
            (&["VARCHAR(40)", "varchar (40)"], ColumnType::VarChar(40)),
            (&["BLOB"], ColumnType::Bytes),
            (&["DATE"], ColumnType::Date),
            (&["TIME"], ColumnType::Time),
            (&["DATETIME", "TIMESTAMP"], ColumnType::Timestamp),
            (&["JSON"], ColumnType::Json),
        ],
    );
}

#[test]
fn other_types_are_unknown() {
    check_unknown(
        Engine::Postgres,
        &[
            "",
            "json",
            "character(4)",
            "time with time zone",
            "interval",
            "int4range",
            "numeric",
            "numeric(29,2)",
            "numeric(2,3)",
            "numeric(3,-1)",
            "interval[]",
            "datetime",
        ],
    );
    check_unknown(
        Engine::MySql,
        &[
            "",
            "tinyint",
            "tinyint(1) unsigned",
            "int unsigned",
            "bigint unsigned zerofill",
            "decimal(29,2)",
            "decimal(10,2) unsigned",
            "binary(16)",
            "year",
            "bit(1)",
            "geometry",
            "varchar(0)",
            "integer[]",
        ],
    );
    check_unknown(
        Engine::Sqlite,
        &[
            "",
            "MONEY",
            "VARCHAR",
            "VARCHAR(0)",
            "DECIMAL(10,2)",
            "TEXT(",
        ],
    );
}

#[test]
fn postgres_arrays_hold_their_elements() {
    assert_eq!(
        column_type(Engine::Postgres, "character varying(3)[]"),
        DatabaseColumnType::Array(Box::new(DatabaseColumnType::Known(ColumnType::VarChar(3))))
    );
}

#[test]
fn mysql_labels_are_read_as_written() {
    let labels = |texts: &[&str]| texts.iter().map(|text| (*text).to_owned()).collect();

    assert_eq!(
        column_type(
            Engine::MySql,
            r"enum('new','it''s, (ok)','a\\b','\0\n\r','')"
        ),
        DatabaseColumnType::Enum(labels(&["new", "it's, (ok)", r"a\b", "\0\n\r", ""]))
    );
    assert_eq!(
        column_type(Engine::MySql, "SET('one', 'två')"),
        DatabaseColumnType::Set(labels(&["one", "två"]))
    );
    check_unknown(
        Engine::MySql,
        &[
            "enum()",
            "enum('a'",
            "enum('a)",
            "enum('a' 'b')",
            "enum(a)",
            r"enum('a\",
        ],
    );
    check_unknown(Engine::Postgres, &["enum('a')"]);
}
