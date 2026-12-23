//! The generated source of enums and composites, and the compile-time
//! check of an application's enum's labels.
//!
//! Labels and type names are written as escaped string literals, as in
//! [`render`](super::render).

use super::casing;
use super::derives::{COMPOSITE_STRUCT, ENUM, SET_ENUM, SET_ENUM_WRITTEN};
use super::model::{CompositeItem, EnumItem, EnumKind, Storage};
use super::names;
use super::render::{doc, given, header, line};
use super::type_docs;
use super::types::Types;

/// The source of the enums and composites of `types`, each followed by a
/// blank line.
pub(super) fn source(out: &mut String, types: &Types<'_>) {
    for item in &types.enums {
        match item.kind {
            EnumKind::Generated => enumeration(out, item, &types.enums),
            EnumKind::Existing => existing(out, item),
        }

        out.push('\n');
    }

    for item in &types.composites {
        composite(out, item);
        out.push('\n');
    }
}

/// The enum `item`, one of `enums`.
fn enumeration(out: &mut String, item: &EnumItem<'_>, enums: &[EnumItem<'_>]) {
    let built_in = match item.storage {
        Storage::Label => &ENUM[..],
        Storage::Bits => &SET_ENUM[..SET_ENUM_WRITTEN],
    };
    let enum_value = enum_value(item);

    header(
        out,
        &type_docs::enumeration(item, enums),
        built_in,
        &item.derives,
        enum_value.as_deref(),
        &item.attributes,
    );
    line(out, format_args!("pub enum {} {{", item.name));

    let variants = item.variants.iter().zip(item.labels);

    for (((variant, label), bit), said) in variants.zip(&item.bits).zip(&item.said) {
        doc(out, "    ", &type_docs::variant(&said.docs, label));

        if casing::label(item.casing, variant) != *label {
            line(out, format_args!("    #[enum_value(rename = {label:?})]"));
        }

        given(out, "    ", &said.attributes);

        match item.storage {
            Storage::Label => line(out, format_args!("    {variant},")),
            Storage::Bits => line(out, format_args!("    {variant} = {bit},")),
        }
    }

    line(out, format_args!("}}"));
}

/// The `#[enum_value(..)]` of the generated enum `item`, if it needs one.
fn enum_value(item: &EnumItem<'_>) -> Option<String> {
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

    match options.is_empty() {
        true => None,
        false => Some(format!("#[enum_value({})]", options.join(", "))),
    }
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
    let schema = match &item.ty.schema {
        Some(schema) => format!("schema = {schema:?}, "),
        None => String::new(),
    };

    header(
        out,
        &type_docs::composite(item),
        &COMPOSITE_STRUCT,
        &item.derives,
        Some(&format!("#[composite({schema}name = {:?})]", item.ty.name)),
        &item.attributes,
    );
    line(out, format_args!("pub struct {} {{", item.name));

    for field in &item.fields {
        doc(
            out,
            "    ",
            &super::docs::field(&field.docs, field.attribute, field.domain),
        );

        if names::unraw(&field.name) != field.attribute.name {
            line(
                out,
                format_args!("    #[composite(rename = {:?})]", field.attribute.name),
            );
        }

        given(out, "    ", &field.attributes);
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
