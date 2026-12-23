//! The `--` comments of SQL migrations in the rustdoc of generated types.

use super::*;

/// The doc attributes of `lines`, each indented by `indent`.
fn docs(indent: &str, lines: &[&str]) -> String {
    lines
        .iter()
        .map(|line| match line.is_empty() {
            true => format!("{indent}#[doc = \"\"]\n"),
            false => format!("{indent}#[doc = {:?}]\n", format!(" {line}")),
        })
        .collect()
}

/// `notes`, whose `--` comments hold Markdown and HTML, with a stored
/// comment on a column that another `--` comment comes before, and one that
/// the `--` comment repeats.
fn notes() -> DatabaseTable {
    let mut title = column("title", "text", ColumnType::Text);
    let mut body = column("body", "text", ColumnType::Text);

    title.docs = Some("```rust\n<b>title</b>".to_owned());
    title.comment = Some("Shown in lists".to_owned());
    body.docs = Some("  The text.\nAll of it.".to_owned());
    body.comment = Some("The text.\r\nAll of it.  ".to_owned());

    let mut notes = table("notes", vec![identity(), title, body], &["id"]);

    notes.docs = Some("# Notes".to_owned());

    notes
}

#[test]
fn sql_comments_are_escaped_before_the_stored_one_and_written_once() {
    let generated = source(
        &postgres(vec![notes()]),
        &SchemaOptions::new(Engine::Postgres),
    );

    for expected in [
        docs("", &["\\# Notes", "", "The table `notes`."]),
        docs(
            "    ",
            &[
                "\\`\\`\\`rust",
                "\\<b\\>title\\<\\/b\\>",
                "",
                "Shown in lists",
                "",
                "Database type `text`.",
            ],
        ),
        docs(
            "    ",
            &["The text\\.", "All of it\\.", "", "Database type `text`."],
        ),
    ] {
        assert!(generated.contains(&expected), "{expected}\nin\n{generated}");
    }
}

#[test]
fn enums_composites_and_their_fields_take_sql_comments() {
    let mut mood = enum_type("mood", &["happy"]);
    let mut street = nullable("street", "text", ColumnType::Text);
    let mut schema = postgres(vec![table(
        "people",
        vec![identity(), of_type("mood", None, "mood")],
        &["id"],
    )]);

    mood.docs = Some("How one feels".to_owned());
    street.docs = Some("With its number".to_owned());

    let mut address = composite_type("address", vec![street]);

    address.docs = Some("Where one lives".to_owned());
    schema.types = vec![mood, address];

    let generated = source(&schema, &SchemaOptions::new(Engine::Postgres));

    for expected in [
        docs("", &["How one feels", "", "The PostgreSQL enum `mood`."]),
        docs("", &["Where one lives", ""]),
        docs("    ", &["With its number", "", "Database type `text`."]),
    ] {
        assert!(generated.contains(&expected), "{expected}\nin\n{generated}");
    }
}
