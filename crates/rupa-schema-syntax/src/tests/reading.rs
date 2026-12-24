//! What a migration is read as.

use proc_macro2::TokenStream;

use super::change;
use crate::{EntityAttributes, Step, Target, text};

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
