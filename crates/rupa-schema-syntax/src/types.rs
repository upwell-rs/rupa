//! `create_type` and `alter_type`.

use std::mem;

use syn::ext::IdentExt as _;
use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{
    Attribute, DeriveInput, Expr, Field, FieldMutability, Ident, LitStr, Token, Variant,
    Visibility, braced, parse_quote,
};

use crate::body::{Builder, end_block, only_docs, to};
use crate::composite::CompositeFields;
use crate::copied::{self, Place, Split, Target};
use crate::enums::EnumLabels;
use crate::name::{self, ObjectName};
use crate::step::{CreateType, Created, Position, Step, TypeChange, TypeKind};
use crate::ty::{ColumnType, Written, literal_number};

/// A created type as read, before its step is added.
struct Declared {
    item: DeriveInput,
    created: Created,
    split: Split,
    /// What each variant or field says about generated code.
    members: Vec<(LitStr, Split)>,
}

/// Reads `enum` or `struct`, which say what a type is.
pub(crate) fn kind(input: ParseStream<'_>) -> syn::Result<TypeKind> {
    if input.parse::<Option<Token![enum]>>()?.is_some() {
        return Ok(TypeKind::Enum);
    }

    match input.parse::<Option<Token![struct]>>()? {
        Some(_) => Ok(TypeKind::Composite),
        None => Err(input.error("expected `enum` or `struct`, which say what the type is")),
    }
}

/// Reads `"name" enum Name { .. }` or `"name" struct Name { .. }`.
pub(crate) fn create(
    builder: &mut Builder,
    input: ParseStream<'_>,
    attributes: Vec<Attribute>,
) -> syn::Result<()> {
    let name = name::object(input)?;
    let kind = kind(input)?;
    let ident: Ident = input.parse()?;
    let declared = match kind {
        TypeKind::Enum => enumeration(input, &name, &ident, attributes)?,
        TypeKind::Composite => composite(builder, input, &name, &ident, attributes)?,
    };

    builder.push(Step::CreateType(Box::new(CreateType {
        name: name.clone(),
        item: declared.item,
        created: declared.created,
    })));
    builder.declare(ident, kind);
    builder.describe(Target::Type(name.clone()), declared.split)?;

    for (member, split) in declared.members {
        let ty = name.clone();

        builder.describe(Target::Member { ty, member }, split)?;
    }

    end_block(input)
}

fn enumeration(
    input: ParseStream<'_>,
    name: &ObjectName,
    ident: &Ident,
    attributes: Vec<Attribute>,
) -> syn::Result<Declared> {
    let mut split = Split::of(attributes, &copied::ENUM)?;
    let own = mem::take(&mut split.own);

    refuse_other_name(&own, name)?;

    let named = named(name, &parse_quote!(enum_value));
    let mut variants: Punctuated<Variant, Token![,]> = Punctuated::new();
    let mut members = Vec::new();
    let mut bits = Vec::new();
    let block;

    braced!(block in input);

    for mut variant in Punctuated::<Variant, Token![,]>::parse_terminated(&block)? {
        members.push(own_attributes(&mut variant.attrs, &copied::VARIANT)?);
        bits.push(bit(&variant, bits.last().copied())?);
        variants.push(variant);
    }

    let item: DeriveInput = parse_quote!(#named #(#own)* enum #ident { #variants });
    let labels = EnumLabels::parse(&item)?.labels;
    let members = labels
        .iter()
        .map(|label| LitStr::new(&label.text, label.variant.span()))
        .zip(members)
        .collect();
    let created = labels.into_iter().map(|label| label.text).zip(bits);

    Ok(Declared {
        created: Created::Enum(created.collect()),
        item,
        split,
        members,
    })
}

fn composite(
    builder: &Builder,
    input: ParseStream<'_>,
    name: &ObjectName,
    ident: &Ident,
    attributes: Vec<Attribute>,
) -> syn::Result<Declared> {
    let mut split = Split::of(attributes, &copied::COMPOSITE)?;
    let own = mem::take(&mut split.own);

    refuse_other_name(&own, name)?;

    let named = named(name, &parse_quote!(composite));
    let mut fields: Punctuated<Field, Token![,]> = Punctuated::new();
    let mut members = Vec::new();
    let mut types = Vec::new();
    let block;

    braced!(block in input);

    while !block.is_empty() {
        let mut attrs = block.call(Attribute::parse_outer)?;
        let ident: Ident = block.parse()?;
        let colon_token = block.parse()?;
        let written = field_type(&block, builder)?;
        let Written::Rust { ty, .. } = &written.written else {
            return Err(syn::Error::new(
                ident.span(),
                format!(
                    "a field `create_type` declares has a Rust type; add this one with \
                     `alter_type \"..\" {{ add {ident}: Option<..>; }}`"
                ),
            ));
        };

        members.push(own_attributes(&mut attrs, &copied::FIELD)?);
        fields.push(Field {
            attrs,
            vis: Visibility::Inherited,
            mutability: FieldMutability::None,
            ident: Some(ident),
            colon_token: Some(colon_token),
            ty: ty.clone(),
        });
        types.push(written);

        if !block.is_empty() {
            block.parse::<Token![,]>()?;
        }
    }

    let item: DeriveInput = parse_quote!(#named #(#own)* struct #ident { #fields });
    let names: Vec<LitStr> = CompositeFields::parse(&item)?
        .fields
        .iter()
        .map(|field| LitStr::new(&field.name, field.ident.span()))
        .collect();
    let created = names.iter().map(LitStr::value).zip(types).collect();

    Ok(Declared {
        created: Created::Composite(created),
        members: names.into_iter().zip(members).collect(),
        item,
        split,
    })
}

/// Reads `"name" { changes }`.
pub(crate) fn alter(builder: &mut Builder, input: ParseStream<'_>) -> syn::Result<()> {
    let ty = name::object(input)?;
    let block;

    braced!(block in input);

    while !block.is_empty() {
        let attributes = block.call(Attribute::parse_outer)?;
        let at = block.call(Ident::parse_any)?;

        only_docs(&attributes, &at)?;
        builder.at(&at);

        let change = Box::new(change(&block, &at, builder)?);

        block.parse::<Token![;]>()?;
        builder.push(Step::AlterType {
            ty: ty.clone(),
            change,
        });
    }

    end_block(input)
}

/// Reads one change of a type, which `at` starts.
fn change(input: ParseStream<'_>, at: &Ident, builder: &Builder) -> syn::Result<TypeChange> {
    let label = value(input)?;

    Ok(match (at.to_string().as_str(), label) {
        ("add", Some(value)) => TypeChange::AddValue {
            value,
            position: position(input)?,
        },
        ("rename", Some(from)) => TypeChange::RenameValue {
            from,
            to: to(input, |input| input.parse())?,
        },
        ("add", None) => {
            let (name, ty) = field(input, builder)?;

            TypeChange::AddField { name, ty }
        }
        ("rename", None) => TypeChange::RenameField {
            from: name::member(input)?,
            to: to(input, name::member)?,
        },
        ("drop", None) => TypeChange::DropField(name::member(input)?),
        ("change", None) => {
            let (name, ty) = field(input, builder)?;

            TypeChange::ChangeField { name, ty }
        }
        ("drop", Some(_)) => {
            return Err(syn::Error::new(
                at.span(),
                "PostgreSQL can't drop a value of an enum",
            ));
        }
        _ => {
            return Err(syn::Error::new(
                at.span(),
                format!(
                    "unknown change `{at}`; expected `add value \"..\"` or `rename value \"..\" \
                     to \"..\"` for an enum, and `add`, `rename`, `drop` or `change` of a field \
                     for a composite"
                ),
            ));
        }
    })
}

/// Reads `value ".."`, a label rather than a field named `value`.
fn value(input: ParseStream<'_>) -> syn::Result<Option<LitStr>> {
    if !input.peek(Ident) || !input.peek2(LitStr) || input.fork().parse::<Ident>()? != "value" {
        return Ok(None);
    }

    input.parse::<Ident>()?;

    input.parse().map(Some)
}

/// Reads `before ".."` or `after ".."`, if one is there.
fn position(input: ParseStream<'_>) -> syn::Result<Position> {
    let Some(word) = input.parse::<Option<Ident>>()? else {
        return Ok(Position::Last);
    };

    if word == "before" {
        input.parse().map(Position::Before)
    } else if word == "after" {
        input.parse().map(Position::After)
    } else {
        Err(syn::Error::new(
            word.span(),
            "expected `before \"..\"`, `after \"..\"` or `;`",
        ))
    }
}

/// Reads `name: Option<type>`.
fn field(input: ParseStream<'_>, builder: &Builder) -> syn::Result<(LitStr, ColumnType)> {
    let name = name::member(input)?;

    input.parse::<Token![:]>()?;

    Ok((name, field_type(input, builder)?))
}

/// Reads the type of a composite's field.
fn field_type(input: ParseStream<'_>, builder: &Builder) -> syn::Result<ColumnType> {
    let at = input.span();
    let ty = ColumnType::parse(input, builder.created())?;

    match ty.nullable {
        true => Ok(ty),
        false => Err(syn::Error::new(
            at,
            "a field of a composite type is an `Option`: PostgreSQL cannot make one NOT NULL",
        )),
    }
}

/// The attribute `path` that gives a Rust type the name `name`.
fn named(name: &ObjectName, path: &Ident) -> Attribute {
    let ObjectName { schema, name } = name;

    match schema {
        Some(schema) => parse_quote!(#[#path(schema = #schema, name = #name)]),
        None => parse_quote!(#[#path(name = #name)]),
    }
}

/// Refuses a `schema` or `name` in the type's own attributes `own` that
/// differs from what `create_type` gives, `name`: the derive would merge the
/// two and name another type than the migration does.
fn refuse_other_name(own: &[Attribute], name: &ObjectName) -> syn::Result<()> {
    for attribute in own {
        attribute.parse_nested_meta(|meta| {
            let given = if meta.path.is_ident("schema") {
                name.schema.as_ref()
            } else if meta.path.is_ident("name") {
                Some(&name.name)
            } else {
                if meta.input.peek(Token![=]) {
                    meta.value()?.parse::<Expr>()?;
                }

                return Ok(());
            };
            let written: LitStr = meta.value()?.parse()?;

            match given.is_some_and(|given| given.value() == written.value()) {
                true => Ok(()),
                false => Err(syn::Error::new(
                    written.span(),
                    "`create_type` names the type; write the name there, as \
                     `create_type \"s\".\"t\"`",
                )),
            }
        })?;
    }

    Ok(())
}

/// Leaves in `attributes` what the type's derive reads, and gives the rest.
fn own_attributes(attributes: &mut Vec<Attribute>, place: &Place) -> syn::Result<Split> {
    let mut split = Split::of(mem::take(attributes), place)?;

    *attributes = mem::take(&mut split.own);

    Ok(split)
}

/// The bit of `variant` in an `EnumSet`, its discriminant: one more than
/// that of the variant before it, or what it says.
fn bit(variant: &Variant, before: Option<i64>) -> syn::Result<i64> {
    let Some((_, discriminant)) = &variant.discriminant else {
        return Ok(before.map_or(0, |bit| bit.saturating_add(1)));
    };

    literal_number(discriminant)
}
