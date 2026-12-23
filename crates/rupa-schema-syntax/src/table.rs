//! `create_table` and `alter_table`.

use syn::ext::IdentExt as _;
use syn::parse::ParseStream;
use syn::punctuated::Punctuated;
use syn::{Attribute, Ident, LitStr, Token, braced, parenthesized};

use crate::body::{Builder, end_block, only_docs, to};
use crate::column::Column;
use crate::copied::{self, Split, Target};
use crate::name::{self, ObjectName};
use crate::step::{CreateTable, Step};

/// Reads `"name" { columns }`.
pub(crate) fn create(
    builder: &mut Builder,
    input: ParseStream<'_>,
    attributes: Vec<Attribute>,
) -> syn::Result<()> {
    let name = name::object(input)?;
    let mut split = Split::of(attributes, &copied::TABLE)?;
    let mut columns = Vec::new();
    let mut described = Vec::new();
    let block;

    braced!(block in input);

    while !block.is_empty() {
        let attributes = block.call(Attribute::parse_outer)?;
        let (column, about) = Column::parse(&block, attributes, builder.created())?;

        described.push((column.name.clone(), about));
        columns.push(column);

        if !block.is_empty() {
            block.parse::<Token![,]>()?;
        }
    }

    builder.push(Step::CreateTable(CreateTable {
        name: name.clone(),
        comment: split.comment.take(),
        columns,
    }));
    builder.describe(Target::Table(name.clone()), split)?;

    for (column, about) in described {
        let table = name.clone();

        builder.describe(Target::Column { table, column }, about)?;
    }

    end_block(input)
}

/// Reads `"name" { changes }`. Attributes on it are about the table as it
/// is before the changes; its doc comment is about the step, so it isn't
/// kept.
pub(crate) fn alter(
    builder: &mut Builder,
    input: ParseStream<'_>,
    attributes: Vec<Attribute>,
) -> syn::Result<()> {
    let table = name::object(input)?;
    let mut split = Split::of(attributes, &copied::TABLE)?;
    let block;

    split.docs = None;
    braced!(block in input);

    if let Some(comment) = split.comment.take() {
        builder.push(Step::CommentTable {
            table: table.clone(),
            comment,
        });
    }

    builder.describe(Target::Table(table.clone()), split)?;

    while !block.is_empty() {
        change(builder, &block, &table)?;
        block.parse::<Token![;]>()?;
    }

    end_block(input)
}

/// Reads one change of `table`.
fn change(builder: &mut Builder, input: ParseStream<'_>, table: &ObjectName) -> syn::Result<()> {
    let attributes = input.call(Attribute::parse_outer)?;
    let at = input.call(Ident::parse_any)?;
    let table = table.clone();

    builder.at(&at);

    if at == "add" {
        return add(builder, input, table, attributes);
    }

    only_docs(&attributes, &at)?;

    let step = if at == "drop" {
        Step::DropColumn {
            table,
            column: name::member(input)?,
        }
    } else if at == "rename" {
        Step::RenameColumn {
            table,
            from: name::member(input)?,
            to: to(input, name::member)?,
        }
    } else {
        return Err(syn::Error::new(
            at.span(),
            format!(
                "unknown change `{at}`; expected `add name: type`, `rename name to name` or \
                 `drop name`; write any other as a `sql` step"
            ),
        ));
    };

    builder.push(step);

    Ok(())
}

/// Reads a column to add, whose attributes may be before or after `add`.
fn add(
    builder: &mut Builder,
    input: ParseStream<'_>,
    table: ObjectName,
    mut attributes: Vec<Attribute>,
) -> syn::Result<()> {
    attributes.extend(input.call(Attribute::parse_outer)?);

    let key = attributes
        .iter()
        .find(|attribute| attribute.path().is_ident("id"))
        .cloned();
    let (column, about) = Column::parse(input, attributes, builder.created())?;
    let name = column.name.clone();

    if let Some(key) = key {
        return Err(syn::Error::new_spanned(
            key,
            "a primary key is part of `create_table`; add one to a table with a `sql` step",
        ));
    }

    if let Some(references) = &column.references {
        return Err(syn::Error::new(
            references.column.span(),
            "a foreign key is part of `create_table`; add one to a table with a `sql` step",
        ));
    }

    builder.push(Step::AddColumn {
        table: table.clone(),
        column: Box::new(column),
    });

    builder.describe(
        Target::Column {
            table,
            column: name,
        },
        about,
    )
}

/// Reads `(a, b)`, the names of at least one column.
pub(crate) fn columns(input: ParseStream<'_>) -> syn::Result<Vec<LitStr>> {
    let list;
    let parens = parenthesized!(list in input);
    let columns = Punctuated::<LitStr, Token![,]>::parse_terminated_with(&list, name::member)?;

    match columns.is_empty() {
        true => Err(syn::Error::new(parens.span.join(), "expected a column")),
        false => Ok(columns.into_iter().collect()),
    }
}
