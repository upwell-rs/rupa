//! Types as `COLUMN_TYPE` spells them.

use super::*;

/// Checks how each type of `cases`, on the left, is declared.
fn assert_types(cases: &[(&str, &str)]) {
    for (written, declared) in cases {
        let schema = folded(&format!("CREATE TABLE t (c {written})"));

        assert_eq!(
            table(&schema, "t").columns[0].declared,
            *declared,
            "{written}"
        );
    }
}

#[test]
fn numbers_lose_their_width_unless_zeros_fill_it() {
    assert_types(&[
        ("int(11)", "int"),
        ("INTEGER", "int"),
        ("int4 signed", "int"),
        ("int1", "tinyint"),
        ("int2(4)", "smallint"),
        ("int3", "mediumint"),
        ("middleint", "mediumint"),
        ("int8", "bigint"),
        ("bool", "tinyint(1)"),
        ("BOOLEAN", "tinyint(1)"),
        ("tinyint(1)", "tinyint(1)"),
        ("tinyint(4)", "tinyint"),
        ("dec", "decimal(10,0)"),
        ("numeric(8)", "decimal(8,0)"),
        ("fixed(8, 3)", "decimal(8,3)"),
        ("decimal(0)", "decimal(10,0)"),
        ("decimal(0, 0)", "decimal(10,0)"),
        ("float(24)", "float"),
        ("float(25)", "double"),
        ("float4", "float"),
        ("float8", "double"),
        ("real", "double"),
        ("double precision", "double"),
        ("float(7, 2)", "float(7,2)"),
        ("bit", "bit(1)"),
    ]);
}

#[test]
fn unsigned_numbers_are_declared_but_of_no_type_rupa_has() {
    let cases = [
        ("int(10) unsigned", "int unsigned"),
        ("tinyint(1) unsigned", "tinyint unsigned"),
        ("bigint zerofill", "bigint(20) unsigned zerofill"),
        ("int(4) zerofill unsigned", "int(4) unsigned zerofill"),
        ("int(0) zerofill", "int(10) unsigned zerofill"),
        ("tinyint(0) zerofill", "tinyint(3) unsigned zerofill"),
        ("decimal(5, 2) unsigned", "decimal(5,2) unsigned"),
        ("decimal(0) unsigned", "decimal(10,0) unsigned"),
        ("double unsigned", "double unsigned"),
        ("serial", "bigint unsigned"),
    ];

    assert_types(&cases);

    for (written, _) in cases {
        let schema = folded(&format!("CREATE TABLE t (c {written})"));

        assert_eq!(
            table(&schema, "t").columns[0].ty,
            crate::DatabaseColumnType::Unknown,
            "{written}"
        );
    }
}

#[test]
fn text_and_bytes_have_many_names() {
    assert_types(&[
        ("char", "char(1)"),
        ("character(3)", "char(3)"),
        ("nchar(4)", "char(4)"),
        ("national char(4)", "char(4)"),
        ("char varying(9)", "varchar(9)"),
        ("character varying (9)", "varchar(9)"),
        ("nvarchar(9)", "varchar(9)"),
        ("nchar varchar(9)", "varchar(9)"),
        ("national varchar(9)", "varchar(9)"),
        ("national character varying(9)", "varchar(9)"),
        ("varchar(9) character set latin1", "varchar(9)"),
        ("varchar(9) charset binary", "varbinary(9)"),
        ("char(3) byte", "binary(3)"),
        ("char(3) binary", "char(3)"),
        ("text character set 'binary'", "blob"),
        ("mediumtext byte", "mediumblob"),
        ("long", "mediumtext"),
        ("long varchar", "mediumtext"),
        ("long varbinary", "mediumblob"),
        ("text(20)", "tinytext"),
        ("text(300)", "text"),
        ("blob(255)", "tinyblob"),
        ("blob(256)", "blob"),
        ("binary", "binary(1)"),
        ("varbinary(16)", "varbinary(16)"),
        ("json", "json"),
    ]);
}

#[test]
fn how_long_a_text_with_a_length_gets_depends_on_its_characters() {
    assert_unreadable(
        "SELECT 1",
        &[
            "CREATE TABLE t (c TEXT(100))",
            "CREATE TABLE t (c TEXT(20000))",
        ],
    );
}

#[test]
fn times_keep_the_digits_they_have() {
    assert_types(&[
        ("time(0)", "time"),
        ("time(6)", "time(6)"),
        ("datetime(3)", "datetime(3)"),
        ("timestamp", "timestamp"),
        ("year(4)", "year"),
        ("date", "date"),
    ]);
}

#[test]
fn labels_are_spelled_as_the_server_does() {
    assert_types(&[
        ("enum('a', 'b')", "enum('a','b')"),
        (
            "ENUM('a  ', \"it's\", 'back\\slash')",
            r"enum('a','it''s','back\\slash')",
        ),
        ("set('x','y') character set binary", "set('x','y')"),
    ]);
}

#[test]
fn a_type_rupa_doesnt_know_cant_be_read() {
    assert_unreadable(
        "SELECT 1",
        &[
            "CREATE TABLE t (c VECTOR(3))",
            "CREATE TABLE t (c VARCHAR)",
            "CREATE TABLE t (c ENUM('a', x'62'))",
            "CREATE TABLE t (c money)",
        ],
    );
}
