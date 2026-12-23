//! What a migration says of the generated code.

use rupa::migrate::{AttributeTarget, EntityAttributes, PlannedMigration as _};

use crate::support::{Written, assert_same, info};

mod said {
    //! With attributes, whose paths need not resolve here.

    rupa::schema_change! {
        pub Tags;

        up {
            create_type "status" enum Status { #[serde(rename = "x")] New, Old }
            /// Labels attached to notes.
            ///
            /// At most ten.
            #[derive(nowhere::Serialize)]
            #[serde(rename_all = "camelCase")]
            #[entity(get, insert)]
            #[doc(alias = "label")]
            create_table "tags" {
                #[id] id: i64,
                /// Shown.
                #[serde(skip)] #[doc(hidden)] label: String,
            }
            alter_table "app"."notes" { #[serde(default)] add slug: Option<String>; }
        }
    }
}

mod silent {
    //! The same without.

    rupa::schema_change! {
        pub Tags;

        up {
            create_type "status" enum Status { New, Old }
            create_table "tags" { #[id] id: i64, label: String }
            alter_table "app"."notes" { add slug: Option<String>; }
        }
    }
}

info!(said::Tags, silent::Tags);

/// `given` on one line.
fn line(given: &EntityAttributes) -> String {
    let target = match given.target {
        AttributeTarget::Table(table) => table.name.to_owned(),
        AttributeTarget::Column { table, column } => format!("{}.{column}", table.name),
        AttributeTarget::Type(ty) => format!("type {}", ty.name),
        AttributeTarget::Member { ty, member } => format!("type {}.{member}", ty.name),
        _ => "unknown".to_owned(),
    };

    format!(
        "{} {target}: {:?} {}",
        given.after,
        given.docs.unwrap_or_default(),
        given.attributes.join(" ")
    )
}

#[test]
fn attributes_are_a_constant_and_no_part_of_the_plan() {
    let said: Vec<String> = said::Tags::ENTITY_ATTRIBUTES.iter().map(line).collect();

    assert_eq!(
        said,
        [
            r#"1 type status.New: "" #[serde(rename = "x")]"#,
            "2 tags: \"Labels attached to notes.\\n\\nAt most ten.\" #[derive(nowhere::Serialize)] \
             #[serde(rename_all = \"camelCase\")] #[entity(get, insert)] #[doc(alias = \"label\")]",
            r#"2 tags.label: "Shown." #[serde(skip)] #[doc(hidden)]"#,
            r#"3 notes.slug: "" #[serde(default)]"#,
        ]
    );
    assert!(silent::Tags::ENTITY_ATTRIBUTES.is_empty());
    assert_same(said::Tags, Written::new(silent::Tags.plan()));
}
