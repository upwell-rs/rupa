//! The generated source of enums and composites, and the compile-time
//! check of an application's enum's labels.
//!
//! Labels and type names are written as escaped string literals, as in
//! [`render`](super::render).

use super::casing;
use super::derives::{COMPOSITE_STRUCT, ENUM, SET_ENUM, SET_ENUM_WRITTEN};
use super::model::{CompositeItem, EnumItem, EnumKind, Storage};
use super::names;
use super::render::{doc, line};
use super::type_docs;
use super::types::Types;

/// The source of the enums and composites of `types`, each followed by a
/// blank line.
pub(super) fn source(out: &mut String, types: &Types<'_>) {
    for item in &types.enums {
        match item.kind {
            EnumKind::Generated => enumeration(out, item),
            EnumKind::Existing => existing(out, item),
        }

        out.push('\n');
    }

    for item in &types.composites {
        composite(out, item);
        out.push('\n');
    }
}

fn enumeration(out: &mut String, item: &EnumItem<'_>) {
    let built_in = match item.storage {
        Storage::Label => &ENUM[..],
        Storage::Bits => &SET_ENUM[..SET_ENUM_WRITTEN],
    };
    let derives: Vec<&str> = built_in
        .iter()
        .map(|(_, written, _)| *written)
        .chain(item.derives.iter().map(String::as_str))
        .collect();
    let mut options: Vec<String> = Vec::new();

    if let Some(ty) = item.ty {
        if let Some(schema) = &ty.schema {
            options.push(format!("schema = {schema:?}"));
        }

        options.push(format!("name = {:?}", ty.name));
    }

    if let Some(casing) = item.casing {
        options.push(format!("rename_all = {:?}", casing.name()));
    }

    doc(out, "", &type_docs::enumeration(item));
    line(out, format_args!("#[derive({})]", derives.join(", ")));
    line(out, format_args!("#[rupa(crate = __rupa)]"));

    if !options.is_empty() {
        line(out, format_args!("#[enum_value({})]", options.join(", ")));
    }

    for attribute in &item.attributes {
        line(out, format_args!("{attribute}"));
    }

    line(out, format_args!("pub enum {} {{", item.name));

    for (position, (variant, label)) in item.variants.iter().zip(item.labels).enumerate() {
        doc(out, "    ", &[type_docs::variant(label)]);

        if casing::label(item.casing, variant) != *label {
            line(out, format_args!("    #[enum_value(rename = {label:?})]"));
        }

        match item.storage {
            Storage::Label => line(out, format_args!("    {variant},")),
            Storage::Bits => line(out, format_args!("    {variant} = {position},")),
        }
    }

    line(out, format_args!("}}"));
}

/// The check that the application's enum has the labels of its columns,
/// in their order if a set uses it.
fn existing(out: &mut String, item: &EnumItem<'_>) {
    let check = match item.storage {
        Storage::Label => "has_labels",
        Storage::Bits => "has_labels_in_order",
    };
    let labels: Vec<String> = item
        .labels
        .iter()
        .map(|label| format!("{label:?}"))
        .collect();
    let message = format!(
        "the enum `{}` doesn't have the labels of `{}`{}",
        item.name,
        item.key(),
        match item.storage {
            Storage::Label => "",
            Storage::Bits => " in their order",
        }
    );

    line(out, format_args!("const _: () = ::std::assert!("));
    line(
        out,
        format_args!(
            "    __rupa::core::__macro_support::{check}::<{}>(&[{}]),",
            item.name,
            labels.join(", ")
        ),
    );
    line(out, format_args!("    {message:?},"));
    line(out, format_args!(");"));
}

fn composite(out: &mut String, item: &CompositeItem<'_>) {
    let derives: Vec<&str> = COMPOSITE_STRUCT
        .iter()
        .map(|(_, written, _)| *written)
        .chain(item.derives.iter().map(String::as_str))
        .collect();
    let schema = match &item.ty.schema {
        Some(schema) => format!("schema = {schema:?}, "),
        None => String::new(),
    };

    doc(out, "", &type_docs::composite(item));
    line(out, format_args!("#[derive({})]", derives.join(", ")));
    line(out, format_args!("#[rupa(crate = __rupa)]"));
    line(
        out,
        format_args!("#[composite({schema}name = {:?})]", item.ty.name),
    );

    for attribute in &item.attributes {
        line(out, format_args!("{attribute}"));
    }

    line(out, format_args!("pub struct {} {{", item.name));

    for field in &item.fields {
        doc(
            out,
            "    ",
            &super::docs::field(field.attribute, field.domain),
        );

        if names::unraw(&field.name) != field.attribute.name {
            line(
                out,
                format_args!("    #[composite(rename = {:?})]", field.attribute.name),
            );
        }

        line(
            out,
            format_args!(
                "    pub {}: ::std::option::Option<{}>,",
                field.name, field.ty
            ),
        );
    }

    line(out, format_args!("}}"));
}
