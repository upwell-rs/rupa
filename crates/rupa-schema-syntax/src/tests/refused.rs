//! What is refused, and what it says.

use syn::parse_str;

use super::change;
use crate::{SchemaChange, find};

#[test]
fn a_misuse_says_what_is_expected() {
    let cases = [
        (r#"truncate "t";"#, "unknown step `truncate`"),
        (r#"alter_table "t" { move a; }"#, "unknown change `move`"),
        (
            r#"alter_type "t" { drop value "a"; }"#,
            "can't drop a value",
        ),
        (
            r#"alter_type "t" { grow value "a"; }"#,
            "unknown change `grow`",
        ),
        (r#"alter_type "t" { add a: i32; }"#, "is an `Option`"),
        (r#"drop_table "";"#, "a name cannot be empty"),
        (r#"create_index "i" on "t" ();"#, "expected a column"),
        (r#"create_index "i" at "t" (a);"#, "expected `on`"),
        (r#"drop_type "t";"#, "expected `enum` or `struct`"),
        (r#"#[serde(skip)] drop_table "t";"#, "takes no attributes"),
        (r#"#[doc(hidden)] drop_table "t";"#, "takes no attributes"),
        (
            r#"#[doc = include_str!("t.md")] create_table "t" {}"#,
            "must be a string literal",
        ),
        (
            r#"#[doc = concat!("a")] drop_table "t";"#,
            "must be a string literal",
        ),
        (r#"transaction { transaction {} }"#, "can't hold another"),
        (r#"create_table "t" { a: u32 }"#, "no column type is known"),
        (
            r#"create_table "t" { a: Vec<Vec<u64>> }"#,
            "no column type is known",
        ),
        (
            r#"create_table "t" { a: VarChar<N> }"#,
            "write the number itself",
        ),
        (r#"create_table "t" { a: [i32; 4] }"#, "holds bytes"),
        (r#"create_table "t" { a: EnumSet<S> }"#, "created before"),
        (
            r#"create_table "t" { a: kind "s" }"#,
            "expected a Rust type",
        ),
        (
            r#"create_table "t" { #[column(scalar)] a: i32 }"#,
            "unknown `column` option",
        ),
        (
            r#"create_table "t" { #[column(default = CURRENT_TIMESTAMP)] a: NaiveDateTime }"#,
            "expected `now`, SQL in quotes",
        ),
        (
            r#"create_table "t" { #[column(default = 0)] a: i32 }"#,
            "expected `now`, SQL in quotes",
        ),
        (
            r#"create_table "t" { #[column(default = true)] a: bool }"#,
            "expected `now`, SQL in quotes",
        ),
        (
            r#"create_table "t" { #[column(default = now, default = "0")] a: NaiveDate }"#,
            "given twice",
        ),
        (
            r#"alter_table "t" { #[column(default = now)] add a: Option<i64>; }"#,
            "can default to `now`",
        ),
        (
            r#"create_table "t" { #[column(default = now)] a: type "stamp" }"#,
            "can default to `now`",
        ),
        (
            r#"create_table "t" { #[column(default = now)] a: Vec<NaiveDate> }"#,
            "can default to `now`",
        ),
        (
            r#"create_table "t" { #[column(json, default = now)] a: NaiveDate }"#,
            "can default to `now`",
        ),
        (
            r#"create_table "t" { #[column(default = verbatim)] a: NaiveDateTime }"#,
            "expected only SQL in quotes",
        ),
        (
            r#"create_table "t" { #[column(default = verbatim())] a: NaiveDateTime }"#,
            "expected only SQL in quotes",
        ),
        (
            r#"create_table "t" { #[column(default = verbatim(now))] a: NaiveDateTime }"#,
            "expected only SQL in quotes",
        ),
        (
            r#"create_table "t" { #[column(default = verbatim("a", "b"))] a: NaiveDateTime }"#,
            "expected only SQL in quotes",
        ),
        (
            r#"create_table "t" { #[column(default = verbatim = "a")] a: NaiveDateTime }"#,
            "expected only SQL in quotes",
        ),
        (
            r#"create_table "t" { #[column(on_delete = cascade)] a: i32 }"#,
            "add `references",
        ),
        (
            r#"create_table "t" { #[column(references = "u"."id", on_delete = nothing)] a: i32 }"#,
            "expected `cascade`",
        ),
        (
            r#"create_table "t" { #[column(references = "u")] a: i32 }"#,
            "a foreign key references",
        ),
        (
            r#"create_table "t" { #[entity(get)] a: i32 }"#,
            "no meaning on a column",
        ),
        (r#"#[id] create_table "t" {}"#, "no meaning on a table"),
        (
            r#"#[entity(fetch)] create_table "t" {}"#,
            "expected a capability",
        ),
        (
            r#"#[entity(table = "u")] create_table "t" {}"#,
            "expected a capability",
        ),
        (
            r#"#[comment(a)] create_table "t" {}"#,
            "expected `#[comment",
        ),
        (
            r#"alter_table "t" { #[id] add a: i32; }"#,
            "part of `create_table`",
        ),
        (
            r#"alter_table "t" { add #[column(references = "u"."id")] a: i32; }"#,
            "part of `create_table`",
        ),
        (
            r#"#[comment = "c"] create_type "t" enum T { A }"#,
            "no meaning on an enum",
        ),
        (
            r#"create_type "t" enum T { A = N }"#,
            "write the number itself",
        ),
        (
            r#"#[enum_value(name = "u")] create_type "t" enum T { A }"#,
            "write the name there",
        ),
        (
            r#"#[enum_value(schema = "s")] create_type "t" enum T { A }"#,
            "write the name there",
        ),
        (
            r#"#[enum_value(schema = "x")] create_type "s"."t" enum T { A }"#,
            "write the name there",
        ),
        (
            r#"#[composite(schema = "s")] create_type "t" struct T { a: Option<i32> }"#,
            "write the name there",
        ),
        (
            r#"#[composite(name = "u")] create_type "t" struct T { a: Option<i32> }"#,
            "write the name there",
        ),
        (
            r#"#[enum_value(name = "t")] create_type "t" enum T { A }"#,
            "given twice",
        ),
        (
            r#"create_table "t" { #[column(name = "a", name = "b")] a: i32 }"#,
            "given twice",
        ),
        (
            r#"create_table "t" { #[column(name = "a")] #[column(name = "b")] a: i32 }"#,
            "given twice",
        ),
        (
            r#"create_table "t" {
                #[column(references = "a"."id", references = "b"."id")] a: i32
            }"#,
            "given twice",
        ),
        (
            r#"create_table "t" {
                #[column(references = "a"."id", on_delete = restrict, on_delete = cascade)] a: i32
            }"#,
            "given twice",
        ),
        (
            r#"create_table "t" { #[id(generated)] #[id] a: i64 }"#,
            "a second `#[id]`",
        ),
        (r#"create_type "t" struct T { a: i32 }"#, "is an `Option`"),
        (
            r#"create_type "t" struct T { a: Option<type "u"> }"#,
            "add this one with `alter_type",
        ),
    ];

    for (source, expected) in cases {
        let Err(refused) = change(source) else {
            panic!("`{source}` should be refused");
        };
        let refused = refused.to_string();

        assert!(refused.contains(expected), "`{source}`: {refused}");
    }
}

#[test]
fn a_down_takes_neither_transactions_nor_attributes() {
    let cases = [
        ("transaction {}", "runs in one transaction"),
        (r#"#[serde(skip)] create_table "t" {}"#, "belongs in `up`"),
        (r#"#[entity(get)] alter_table "t" {}"#, "belongs in `up`"),
        (
            r#"create_table "t" { #[serde(skip)] a: i32 }"#,
            "belongs in `up`",
        ),
    ];

    for (source, expected) in cases {
        let refused = parse_str::<SchemaChange>(&format!("C; up {{}} down {{ {source} }}"))
            .err()
            .unwrap_or_else(|| panic!("`{source}` should be refused"))
            .to_string();

        assert!(refused.contains(expected), "`{source}`: {refused}");
    }

    let documented = r#"C; up {} down { /// Back.
        create_table "t" { #[id] a: i32 } }"#;

    assert!(parse_str::<SchemaChange>(documented).is_ok());
}

#[test]
fn rupa_is_found_at_one_path() {
    let cases = [
        "#[rupa(crate = a, crate = b)] C; up {}",
        "#[rupa(crate = a)] #[rupa(crate = b)] C; up {}",
    ];

    for source in cases {
        let refused = parse_str::<SchemaChange>(source)
            .expect_err("a second path is refused")
            .to_string();

        assert!(refused.contains("given twice"), "`{source}`: {refused}");
    }
}

#[test]
fn a_file_holds_one_migration() {
    let one = "rupa::schema_change! { A; up {} }";
    let file = |source: &str| parse_str::<syn::File>(source).expect("a file");

    assert!(find(&file("struct A;")).expect("no migration").is_none());
    assert!(find(&file(one)).expect("a migration").is_some());

    let refused = find(&file(&format!("{one} schema_change! {{ B; up {{}} }}")))
        .expect_err("a second migration is refused");

    assert!(refused.to_string().contains("one file is one migration"));
}
