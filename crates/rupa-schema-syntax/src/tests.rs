//! Tests of what `schema_change!` reads and refuses.

use proc_macro2::TokenStream;
use syn::{DeriveInput, parse_str};

use super::{EntityAttributes, SchemaChange, Step, Target, find, text};

/// Every reason `parse` refuses the type `source` declares.
pub(crate) fn refusals(
    source: &str,
    parse: impl Fn(&DeriveInput) -> syn::Result<()>,
) -> Vec<String> {
    let input = parse_str(source).expect("a type");

    match parse(&input) {
        Ok(()) => panic!("`{source}` should be refused"),
        Err(e) => e.into_iter().map(|e| e.to_string()).collect(),
    }
}

/// The migration of `up` and, after it, any `down { .. }`.
fn change(up: &str) -> syn::Result<SchemaChange> {
    parse_str(&format!("pub Change; up {{ {up} }}"))
}

/// The steps of `up`, by the name of each.
fn steps(up: &str) -> Vec<&'static str> {
    let change = change(up).unwrap_or_else(|e| panic!("`{up}` should parse: {e}"));

    change.up.steps.iter().map(name).collect()
}

fn name(step: &Step) -> &'static str {
    match step {
        Step::CreateTable(_) => "create_table",
        Step::DropTable(_) => "drop_table",
        Step::RenameTable { .. } => "rename_table",
        Step::CommentTable { .. } => "comment_table",
        Step::AddColumn { .. } => "add_column",
        Step::DropColumn { .. } => "drop_column",
        Step::RenameColumn { .. } => "rename_column",
        Step::CreateIndex(_) => "create_index",
        Step::DropIndex { .. } => "drop_index",
        Step::AddUnique { .. } => "add_unique",
        Step::CreateType(_) => "create_type",
        Step::AlterType { .. } => "alter_type",
        Step::RenameType { .. } => "rename_type",
        Step::DropType { .. } => "drop_type",
        Step::Sql(_) => "sql",
        Step::Commit => "commit",
    }
}

/// `about` as `after target: docs attributes`.
fn described(about: &EntityAttributes) -> String {
    let target = match &about.target {
        Target::Table(table) => table.name.value(),
        Target::Column { table, column } => format!("{}.{}", table.name.value(), column.value()),
        Target::Type(ty) => format!("type {}", ty.name.value()),
        Target::Member { ty, member } => format!("type {}.{}", ty.name.value(), member.value()),
    };
    let attributes: Vec<String> = about
        .attributes
        .iter()
        .map(|attribute| {
            let list = attribute
                .meta
                .require_list()
                .map(|list| list.tokens.clone());

            text(list.unwrap_or_default())
        })
        .collect();

    format!(
        "{} {target}: {:?} {}",
        about.after,
        about.docs.as_deref().unwrap_or_default(),
        attributes.join(" "),
    )
}

#[test]
fn a_block_is_its_steps_in_order() {
    let cases: [(&str, &[&str]); 5] = [
        ("", &[]),
        (
            r#"alter_table "t" { add a: i32; rename a to b; drop b; } drop_table "t";"#,
            &["add_column", "rename_column", "drop_column", "drop_table"],
        ),
        (
            r#"#[comment = "c"] alter_table "t" { drop "a b"; };"#,
            &["comment_table", "drop_column"],
        ),
        (
            r#"alter_type "t" { add value "a" before "b"; rename value "a" to "c";
                add value: Option<i32>; rename value to other; drop other; }"#,
            &["alter_type"; 5],
        ),
        (
            r#"drop_type enum "t"; rename_type struct "s"."a" to "b"; sql r"SELECT 1";"#,
            &["drop_type", "rename_type", "sql"],
        ),
    ];

    for (source, expected) in cases {
        assert_eq!(steps(source), expected, "{source}");
    }
}

#[test]
fn a_transaction_is_parted_from_the_steps_beside_it() {
    let cases: [(&str, &[&str]); 7] = [
        (r#"sql "a"; sql "b";"#, &["sql", "sql"]),
        (r#"transaction { sql "a"; sql "b"; }"#, &["sql", "sql"]),
        (
            r#"sql "a"; transaction { sql "b"; } sql "c"; sql "d";"#,
            &["sql", "commit", "sql", "commit", "sql", "sql"],
        ),
        (
            r#"transaction { sql "a"; } transaction { sql "b"; }"#,
            &["sql", "commit", "sql"],
        ),
        (
            r#"transaction {} sql "a"; transaction {} transaction {}"#,
            &["sql"],
        ),
        (
            r#"sql "a"; transaction {} sql "b";"#,
            &["sql", "commit", "sql"],
        ),
        ("transaction {}", &[]),
    ];

    for (source, expected) in cases {
        assert_eq!(steps(source), expected, "{source}");
    }
}

#[test]
fn attributes_are_kept_with_the_step_they_follow() {
    let change = change(
        r#"
        sql "first";
        /// Labels.
        ///
        ///  Indented.
        #[derive(serde::Serialize)]
        #[entity(get, insert)]
        create_table "tags" {
            #[id] id: i64,
            /// Shown.
            #[column(name = "text")] #[serde(skip)] label: String,
        }
        /// Says what the step does.
        #[serde(default)]
        alter_table "tags" { #[serde(rename = "n")] add note: Option<String>; }
        /// A status.
        #[derive(Extra)]
        create_type "status" enum Status { #[serde(rename = "x")] New, Old }
        "#,
    )
    .expect("a migration");
    let described: Vec<String> = change.up.attributes.iter().map(described).collect();

    assert_eq!(
        described,
        [
            "2 tags: \"Labels.\\n\\n Indented.\" serde::Serialize get, insert",
            "2 tags.text: \"Shown.\" skip",
            "2 tags: \"\" default",
            "3 tags.note: \"\" rename = \"n\"",
            "4 type status: \"A status.\" Extra",
            "4 type status.New: \"\" rename = \"x\"",
        ]
    );
}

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

#[test]
fn tokens_are_written_as_source() {
    let cases = [
        r#"#[serde(rename_all = "camelCase", with = "a::b")]"#,
        "#[derive(::serde::Serialize, Clone)]",
        "#[cfg(not(test))]",
        "#[validate(range(min = -1, max = 'a'))]",
        "#[a::b::<T>]",
    ];

    for source in cases {
        let tokens: TokenStream = source.parse().expect("tokens");
        let written = text(tokens.clone());
        let again: TokenStream = written.parse().expect("the written tokens");

        assert_eq!(again.to_string(), tokens.to_string(), "{written}");
        assert_eq!(written.replace(' ', ""), source.replace(' ', ""));
    }

    assert_eq!(text(cases[0].parse().expect("tokens")), cases[0]);
    assert_eq!(text(cases[1].parse().expect("tokens")), cases[1]);
}
