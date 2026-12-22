//! The types, defaults and constraints of columns and domains.

use super::{fold, folded, refusal, table};
use crate::{DatabaseSchema, DatabaseTypeKind, FoldErrorKind, Supplied};

/// Whether the first domain of `schema` refuses `NULL`.
fn required(schema: &DatabaseSchema) -> bool {
    schema
        .types
        .iter()
        .find_map(|ty| match &ty.kind {
            DatabaseTypeKind::Domain(base) => Some(!base.nullable),
            _ => None,
        })
        .expect("a domain")
}

#[test]
fn a_type_is_declared_as_the_database_spells_it() {
    let cases = [
        ("numeric(10, -- inside\n 2)", "numeric(10,2)"),
        ("varchar(/* n */ 5)", "character varying(5)"),
        ("pg_catalog.bit", "\"bit\""),
        ("pg_catalog.bit(3)", "bit(3)"),
        ("bit", "bit(1)"),
        ("\"order\"", "\"order\""),
    ];

    for (ty, declared) in cases {
        let schema = folded(&format!(
            "CREATE TYPE \"order\" AS ENUM ('a'); CREATE TABLE t (a {ty});"
        ));

        assert_eq!(table(&schema, "t").columns[0].declared, declared, "{ty}");
    }
}

#[test]
fn only_a_default_that_is_null_as_a_whole_supplies_nothing() {
    let cases = [
        ("NULL", None),
        ("(NULL)::varchar(5)", None),
        ("CAST(NULL AS text)", None),
        ("CAST((NULL) AS character varying)::text", None),
        ("NULL::text || 'x'", Some(Supplied::Default)),
        ("CAST(NULL AS text) || 'x'", Some(Supplied::Default)),
        ("(NULL::text || 'x')", Some(Supplied::Default)),
    ];

    for (default, supplied) in cases {
        for script in [
            format!("CREATE TABLE t (a text DEFAULT {default})"),
            format!("CREATE TABLE t (a text); ALTER TABLE t ALTER a SET DEFAULT {default}"),
        ] {
            let schema = folded(&script);

            assert_eq!(
                table(&schema, "t").columns[0].supplied,
                supplied,
                "{script}"
            );
        }
    }
}

#[test]
fn a_default_that_is_set_may_be_any_expression() {
    for default in ["'x' COLLATE \"C\"", "1 IS NOT NULL", "NOT true"] {
        let schema = folded(&format!(
            "CREATE DOMAIN d AS text; ALTER DOMAIN d SET DEFAULT {default};
             CREATE TABLE t (a text, b d); ALTER TABLE t ALTER a SET DEFAULT {default}"
        ));

        for column in &table(&schema, "t").columns {
            assert_eq!(column.supplied, Some(Supplied::Default), "{default}");
        }
    }

    assert!(fold(&["CREATE TABLE t (a text); ALTER TABLE t ALTER a SET DEFAULT"]).is_err());
}

#[test]
fn the_not_null_of_a_domain_goes_by_its_name() {
    let named = "CREATE DOMAIN d AS text CONSTRAINT filled NOT NULL CONSTRAINT short CHECK (true);";
    let unnamed = "CREATE DOMAIN d AS text NOT NULL;";
    let plain = "CREATE DOMAIN d AS text;";
    let cases = [
        (named, "DROP CONSTRAINT filled", false),
        (named, "DROP CONSTRAINT short", true),
        (named, "DROP CONSTRAINT IF EXISTS d_not_null", true),
        (named, "RENAME CONSTRAINT short TO long", true),
        (unnamed, "DROP CONSTRAINT short", true),
        (plain, "ADD NOT NULL", true),
        (plain, "ADD CONSTRAINT filled NOT NULL", true),
        (plain, "ADD CONSTRAINT filled CHECK (VALUE <> '')", false),
        (plain, "DROP CONSTRAINT IF EXISTS d_not_null", false),
    ];

    for (domain, edit, expected) in cases {
        let schema = folded(&format!("{domain} ALTER DOMAIN d {edit};"));

        assert_eq!(required(&schema), expected, "{domain} {edit}");
    }

    let followed = folded(&format!(
        "{named} ALTER DOMAIN d RENAME CONSTRAINT filled TO full;
         ALTER DOMAIN d DROP CONSTRAINT full;"
    ));
    let replaced = folded(&format!(
        "{named} ALTER DOMAIN d DROP NOT NULL; ALTER DOMAIN d ADD CONSTRAINT other NOT NULL;
         ALTER DOMAIN d DROP CONSTRAINT other;"
    ));

    assert!(!required(&followed));
    assert!(!required(&replaced));

    for edit in [
        "DROP CONSTRAINT d_not_null",
        "RENAME CONSTRAINT d_not_null TO filled",
    ] {
        let refused = refusal(&[&format!("{unnamed} ALTER DOMAIN d {edit}")]);

        assert!(
            matches!(*refused.kind, FoldErrorKind::Unreadable),
            "{refused:?}"
        );
    }
}
