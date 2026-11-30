use rupa_core::SqlType;

use super::*;

fn decimal(precision: u8, scale: u8) -> SchemaOp {
    SchemaOp::CreateTable(Table::named("prices").column(ColumnDef::new(
        "amount",
        ColumnType::Decimal { precision, scale },
    )))
}

#[test]
fn a_decimal_is_numeric_decimal_and_a_scaled_integer() {
    let [postgres, mysql, sqlite] = ok(&decimal(6, 2));

    assert_eq!(
        postgres,
        r#"CREATE TABLE "prices" ("amount" NUMERIC(6, 2) NOT NULL)"#
    );
    assert_eq!(
        mysql,
        "CREATE TABLE `prices` (`amount` DECIMAL(6, 2) NOT NULL)"
    );
    assert_eq!(
        sqlite,
        r#"CREATE TABLE "prices" ("amount" INTEGER NOT NULL)"#
    );
}

#[test]
fn sqlite_refuses_more_digits_than_an_integer_holds() {
    let [postgres, mysql, sqlite] = all(&decimal(19, 2));

    assert!(postgres.is_ok() && mysql.is_ok(), "{postgres:?} {mysql:?}");
    assert_eq!(
        sqlite,
        Err(RenderError::Schema(Box::new(
            SchemaError::DecimalPrecision {
                column: "amount",
                precision: 19,
                scale: 2,
                dialect: DialectId::Sqlite,
                max: 18,
            }
        )))
    );
    assert!(ok(&decimal(18, 18))[2].contains("INTEGER"));
}

#[test]
fn impossible_decimals_are_invalid_everywhere() {
    for (precision, scale) in [(4, 6), (66, 2)] {
        let expected = RenderError::Schema(Box::new(SchemaError::InvalidType {
            column: "amount",
            ty: ColumnType::Decimal { precision, scale },
        }));

        assert_eq!(
            all(&decimal(precision, scale)),
            [Err(expected.clone()), Err(expected.clone()), Err(expected)],
            "NUMERIC({precision},{scale})"
        );
    }
}

/// `ColumnType::from(SqlType::Decimal)` has no precision to render.
#[test]
fn a_decimal_from_its_sql_type_alone_is_undeclared_everywhere() {
    let undeclared = ColumnType::from(SqlType::Decimal);
    let table =
        SchemaOp::CreateTable(Table::named("prices").column(ColumnDef::new("amount", undeclared)));
    let expected = RenderError::Schema(Box::new(SchemaError::UndeclaredDecimal {
        column: "amount",
    }));

    assert_eq!(
        all(&table),
        [Err(expected.clone()), Err(expected.clone()), Err(expected)]
    );
    assert_eq!(
        SchemaError::UndeclaredDecimal { column: "amount" }.to_string(),
        "column `amount` is a decimal without a precision and scale: declare it as `Decimal<P, S>`"
    );
}

#[test]
fn a_decimal_default_has_no_literal_form_yet() {
    let table = Table::named("prices").column(
        ColumnDef::new(
            "amount",
            ColumnType::Decimal {
                precision: 6,
                scale: 2,
            },
        )
        .default(ColumnDefault::Value(Value::Decimal(
            rust_decimal::Decimal::ONE,
        ))),
    );

    for (dialect, sql) in [DialectId::Postgres, DialectId::MySql, DialectId::Sqlite]
        .into_iter()
        .zip(all(&SchemaOp::CreateTable(table)))
    {
        assert_eq!(
            sql,
            Err(RenderError::Schema(Box::new(SchemaError::Default {
                column: "amount",
                dialect,
            })))
        );
    }
}

#[test]
fn decimal_casts_never_round_and_sqlite_refuses_them() {
    assert_eq!(
        crate::postgres::Postgres.cast("x", SqlType::Decimal),
        Ok("CAST(x AS numeric)".into())
    );
    assert_eq!(
        crate::mysql::MySql.cast("x", SqlType::Decimal),
        Ok("CAST(x AS DECIMAL(65, 30))".into())
    );
    assert!(matches!(
        crate::sqlite::Sqlite.cast("x", SqlType::Decimal),
        Err(RenderError::UnsupportedCast {
            ty: SqlType::Decimal,
            dialect: DialectId::Sqlite,
            ..
        })
    ));
}
