//! The generated source: the enums and composites, then one entity or
//! `table!` marker per item.
//!
//! Every name and comment from the database is written as an escaped string
//! literal; identifiers and option text were checked before. The output
//! names `rupa` as `__rupa`, which `include_schema!` declares, and the
//! standard library by absolute paths, so a table named like a prelude type
//! shadows nothing.

use std::borrow::Cow;
use std::fmt::{self, Display, Write};

use super::derives::{BUILT_IN, BuiltIn};
use super::docs;
use super::model::{Field, IdKind, Item, ItemKind};
use super::render_types;
use super::types::Types;

/// The source of `types` and `items`.
pub(super) fn source(types: &Types<'_>, items: &[Item<'_>]) -> String {
    let mut out = String::new();

    render_types::source(&mut out, types);

    for (index, item) in items.iter().enumerate() {
        if index > 0 {
            out.push('\n');
        }

        match item.kind {
            ItemKind::Entity => entity(&mut out, item),
            ItemKind::Marker => marker(&mut out, item),
        }
    }

    out
}

fn entity<'i>(out: &mut String, item: &'i Item<'_>) {
    let mut options: Vec<Cow<'i, str>> = vec![Cow::Owned(format!("table = {:?}", item.table.name))];

    if let Some(schema) = &item.table.schema {
        options.push(Cow::Owned(format!("schema = {schema:?}")));
    }

    for flag in item.capabilities.flags() {
        options.push(Cow::Borrowed(flag));
    }

    if let Some(keys) = &item.unique_keys {
        options.push(Cow::Owned(format!("unique_keys({keys})")));
    }

    options.extend(
        item.foreign_keys
            .iter()
            .map(|key| Cow::Borrowed(key.as_str())),
    );

    header(
        out,
        &docs::item(item),
        &BUILT_IN,
        &item.derives,
        Some(&format!("#[entity({})]", options.join(", "))),
        &item.attributes,
    );
    line(out, format_args!("pub struct {} {{", item.name));
    fields(out, "    ", "pub ", item);
    line(out, format_args!("}}"));
}

/// What comes before a generated entity, enum or composite: `docs`, the
/// derives `built_in` and `derives`, the `rupa` crate, the type's own
/// `attribute` if it has one, and the `attributes` options give it.
pub(super) fn header(
    out: &mut String,
    docs: &[String],
    built_in: &[BuiltIn],
    derives: &[String],
    attribute: Option<&str>,
    attributes: &[String],
) {
    let derives: Vec<&str> = built_in
        .iter()
        .map(|(_, written, _)| *written)
        .chain(derives.iter().map(String::as_str))
        .collect();

    doc(out, "", docs);
    line(out, format_args!("#[derive({})]", derives.join(", ")));
    line(out, format_args!("#[rupa(crate = __rupa)]"));

    if let Some(attribute) = attribute {
        line(out, format_args!("{attribute}"));
    }

    given(out, "", attributes);
}

/// The attributes options and migrations give, one per line at `indent`.
pub(super) fn given(out: &mut String, indent: &str, attributes: &[String]) {
    for attribute in attributes {
        line(out, format_args!("{indent}{attribute}"));
    }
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
    fields(out, "        ", "", item);
    line(out, format_args!("    }}"));
    line(out, format_args!("}}"));
}

/// The fields of `item`, each with its docs and attributes, at `indent`.
fn fields(out: &mut String, indent: &str, visibility: &str, item: &Item<'_>) {
    for field in &item.fields {
        doc(
            out,
            indent,
            &docs::field(&field.docs, field.column, field.domain),
        );

        if let Some(id) = id(field) {
            line(out, format_args!("{indent}{id}"));
        }

        if let Some(column) = column(field) {
            line(out, format_args!("{indent}{column}"));
        }

        given(out, indent, &field.attributes);

        line(
            out,
            format_args!("{indent}{visibility}{}: {},", field.name, FieldType(field)),
        );
    }
}

/// The `#[id]` of `field`, if it is an id.
const fn id(field: &Field<'_>) -> Option<&'static str> {
    match field.id {
        Some(IdKind::Identity) => Some("#[id(generated)]"),
        Some(IdKind::Id) => Some("#[id]"),
        None => None,
    }
}

/// The `#[column(..)]` of `field`, if it needs one.
fn column(field: &Field<'_>) -> Option<String> {
    let mut column: Vec<Cow<'_, str>> = Vec::new();
    let default = super::names::unraw(&field.name);

    if default != field.column.name {
        column.push(Cow::Owned(format!("name = {:?}", field.column.name)));
    }

    if field.json {
        column.push(Cow::Borrowed("json"));
    }

    if field.generated && field.id != Some(IdKind::Identity) {
        column.push(Cow::Borrowed("generated"));
    }

    if let Some((target, relation)) = &field.references {
        column.push(Cow::Owned(format!("references = {target}")));

        if let Some(relation) = relation {
            column.push(Cow::Owned(format!("relation = {relation}")));
        }
    }

    match column.is_empty() {
        true => None,
        false => Some(format!("#[column({})]", column.join(", "))),
    }
}

/// A field's type, in an `Option` for a nullable column.
struct FieldType<'a>(&'a Field<'a>);

impl Display for FieldType<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0.column.nullable {
            true => write!(f, "::std::option::Option<{}>", self.0.ty),
            false => f.write_str(&self.0.ty),
        }
    }
}

/// `lines` as `#[doc]` attributes, one per line. The lines are single lines
/// whose database text [`docs`] escaped.
pub(super) fn doc(out: &mut String, indent: &str, lines: &[String]) {
    for text in lines {
        let text = match text.is_empty() {
            true => String::new(),
            false => format!(" {text}"),
        };

        line(out, format_args!("{indent}#[doc = {text:?}]"));
    }
}

pub(super) fn line(out: &mut String, args: fmt::Arguments<'_>) {
    out.write_fmt(args)
        .expect("writing to a String never fails");
    out.push('\n');
}
