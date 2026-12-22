//! The generated source: one entity or `table!` marker per item.
//!
//! Every name and comment from the database is written as an escaped string
//! literal; identifiers and option text were checked before. The output
//! names `rupa` as `__rupa`, which `include_schema!` declares, and the
//! standard library by absolute paths, so a table named like a prelude type
//! shadows nothing.

use std::fmt::Write;

use super::docs;
use super::model::{Field, Item};

/// The source of `items`.
pub(super) fn source(items: &[Item<'_>]) -> String {
    let mut out = String::new();

    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }

        match item.entity {
            true => entity(&mut out, item),
            false => marker(&mut out, item),
        }
    }

    out
}

fn entity(out: &mut String, item: &Item<'_>) {
    let mut derives = vec![
        "::std::fmt::Debug".to_owned(),
        "::std::clone::Clone".to_owned(),
        "__rupa::Entity".to_owned(),
    ];
    let mut options = vec![format!("table = {:?}", item.table.name)];

    derives.extend(item.derives.iter().cloned());

    if let Some(schema) = &item.table.schema {
        options.push(format!("schema = {schema:?}"));
    }

    options.extend(item.capabilities.flags().map(str::to_owned));

    if let Some(keys) = &item.unique_keys {
        options.push(format!("unique_keys({keys})"));
    }

    options.extend(item.foreign_keys.iter().cloned());
    doc(out, "", &docs::item(item));
    line(out, format_args!("#[derive({})]", derives.join(", ")));
    line(out, format_args!("#[rupa(crate = __rupa)]"));
    line(out, format_args!("#[entity({})]", options.join(", ")));

    for attribute in &item.attributes {
        line(out, format_args!("{attribute}"));
    }

    line(out, format_args!("pub struct {} {{", item.name));

    for field in &item.fields {
        doc(out, "    ", &docs::field(field.column));

        for attribute in attributes(field) {
            line(out, format_args!("    {attribute}"));
        }

        line(
            out,
            format_args!("    pub {}: {},", field.name, field_type(field)),
        );
    }

    line(out, format_args!("}}"));
}

fn marker(out: &mut String, item: &Item<'_>) {
    let table = match &item.table.schema {
        Some(schema) => format!("{schema:?}.{:?}", item.table.name),
        None => format!("{:?}", item.table.name),
    };

    line(out, format_args!("__rupa::table! {{"));
    doc(out, "    ", &docs::item(item));
    line(out, format_args!("    #[rupa(crate = __rupa)]"));
    line(out, format_args!("    pub {} = {table} {{", item.name));

    for field in &item.fields {
        doc(out, "        ", &docs::field(field.column));

        for attribute in attributes(field) {
            line(out, format_args!("        {attribute}"));
        }

        line(
            out,
            format_args!("        {}: {},", field.name, field_type(field)),
        );
    }

    line(out, format_args!("    }}"));
    line(out, format_args!("}}"));
}

/// rupa's attributes of `field`, then the options'.
fn attributes(field: &Field<'_>) -> Vec<String> {
    let mut written = Vec::new();
    let mut column = Vec::new();
    let default = super::names::unraw(&field.name);

    if field.identity {
        written.push("#[id(generated)]".to_owned());
    } else if field.id {
        written.push("#[id]".to_owned());
    }

    if default != field.column.name {
        column.push(format!("name = {:?}", field.column.name));
    }

    if field.json {
        column.push("json".to_owned());
    }

    if field.generated && !field.identity {
        column.push("generated".to_owned());
    }

    if let Some((target, relation)) = &field.references {
        column.push(format!("references = {target}"));

        if let Some(relation) = relation {
            column.push(format!("relation = {relation}"));
        }
    }

    if !column.is_empty() {
        written.push(format!("#[column({})]", column.join(", ")));
    }

    written.extend(field.attributes.iter().cloned());

    written
}

fn field_type(field: &Field<'_>) -> String {
    match field.column.nullable {
        true => format!("::std::option::Option<{}>", field.ty),
        false => field.ty.clone(),
    }
}

/// `lines` as `#[doc]` attributes, one per line of their text. A line can't
/// open a code block, which rustdoc would run as a doctest: leading
/// whitespace is dropped, and a leading fence is escaped.
fn doc(out: &mut String, indent: &str, lines: &[String]) {
    for text in lines.iter().flat_map(|text| text.split('\n')) {
        let text = text.trim();
        let text = match text.starts_with("```") || text.starts_with("~~~") {
            true => format!(" \\{text}"),
            false if text.is_empty() => String::new(),
            false => format!(" {text}"),
        };

        line(out, format_args!("{indent}#[doc = {text:?}]"));
    }
}

fn line(out: &mut String, args: std::fmt::Arguments<'_>) {
    out.write_fmt(args)
        .expect("writing to a String never fails");
    out.push('\n');
}
