//! The plan of the steps, one builder call for each.

use rupa_migrate::__core::Reference;
use rupa_migrate::schema::{
    ForeignKey, Index, IndexColumn, ReferentialAction, Table, TypeChange, Unique, ValuePosition,
};
use rupa_migrate::{EntityAttributes, Plan};
use rupa_schema_syntax::{
    CreateIndex, CreateTable, OnDelete, Position, References, SchemaChange, Step,
};
use syn::LitStr;

use super::columns::Types;
use super::marks;
use super::names::{Unknown, kind, list, table, text, ty};
use crate::SourcePosition;
use crate::schema::{Places, UnknownPart};

/// What applying a `schema_change!` does.
#[derive(Debug)]
pub(crate) struct Lowered {
    pub(crate) plan: Plan,
    pub(crate) attributes: Vec<EntityAttributes>,
    /// Where the plan and the attributes are written in the file.
    pub(crate) places: Places,
}

/// The plan of `change`'s `up`, and what it says of the generated code.
pub(crate) fn lower(change: &SchemaChange) -> Result<Lowered, Unknown> {
    let mut types = Types::default();
    let plan = change
        .up
        .steps
        .iter()
        .try_fold(Plan::new(), |plan, own| step(plan, own, &mut types))?;
    let attributes = change
        .up
        .attributes
        .iter()
        .map(marks::lower)
        .collect::<Result<_, _>>()?;

    let places = Places {
        operations: change
            .up
            .spans
            .iter()
            .copied()
            .map(SourcePosition::of)
            .collect(),
        attributes: change
            .up
            .attributes
            .iter()
            .map(|given| SourcePosition::of(given.span))
            .collect(),
    };

    Ok(Lowered {
        plan,
        attributes,
        places,
    })
}

fn step<'a>(plan: Plan, step: &'a Step, types: &mut Types<'a>) -> Result<Plan, Unknown> {
    Ok(match step {
        Step::CreateTable(created) => plan.create_table(create_table(created, types)?),
        Step::DropTable(name) => plan.drop_table(table(name)),
        Step::RenameTable {
            table: name, to, ..
        } => plan.rename_table(table(name), text(to)),
        Step::CommentTable {
            table: name,
            comment,
            ..
        } => plan.comment_table(table(name), Some(text(comment))),
        Step::AddColumn {
            table: name,
            column,
            ..
        } => plan.add_column_to(table(name), types.def(column)?),
        Step::DropColumn {
            table: name,
            column,
            ..
        } => plan.drop_column(table(name), text(column)),
        Step::RenameColumn {
            table: name,
            from,
            to,
            ..
        } => plan.rename_column(table(name), text(from), text(to)),
        Step::CreateIndex(index) => plan.create_index(create_index(index)),
        Step::DropIndex {
            name, table: of, ..
        } => plan.drop_index(table(of), text(name)),
        Step::AddUnique {
            name,
            table: of,
            columns,
            ..
        } => plan.add_constraint(table(of), Unique::new(text(name), untyped(columns))),
        Step::CreateType(created) => plan.create_type(types.create(created)?),
        Step::AlterType {
            ty: name, change, ..
        } => plan.alter_type(ty(name), type_change(change, types)?),
        Step::RenameType {
            ty: name,
            kind: of,
            to,
            ..
        } => plan.rename_type(ty(name), kind(*of)?, text(to)),
        Step::DropType {
            ty: name, kind: of, ..
        } => plan.drop_type(ty(name), kind(*of)?),
        Step::Sql(sql) => plan.sql(text(sql)),
        Step::Commit => plan.commit(),
        _ => return Err(Unknown(UnknownPart::Step)),
    })
}

fn create_table(created: &CreateTable, types: &Types<'_>) -> Result<Table, Unknown> {
    let keys: Vec<&'static str> = created
        .columns
        .iter()
        .filter(|column| column.key.is_some())
        .map(|column| text(&column.name))
        .collect();
    let mut lowered = Table::at(table(&created.name));

    for column in &created.columns {
        lowered = lowered.column(types.def(column)?);
    }

    if !keys.is_empty() {
        lowered = lowered.primary_key(keys);
    }

    for column in &created.columns {
        if let Some(references) = &column.references {
            lowered = lowered.foreign_key(foreign_key(&column.name, references)?);
        }
    }

    if let Some(comment) = &created.comment {
        lowered = lowered.comment(text(comment));
    }

    Ok(lowered)
}

fn foreign_key(column: &LitStr, references: &References) -> Result<ForeignKey, Unknown> {
    let key = ForeignKey::new(
        [text(column)],
        Reference {
            table: table(&references.table),
            columns: list(vec![text(&references.column)]),
        },
    );
    let action = match references.on_delete {
        None => return Ok(key),
        Some(OnDelete::NoAction) => ReferentialAction::NoAction,
        Some(OnDelete::Restrict) => ReferentialAction::Restrict,
        Some(OnDelete::Cascade) => ReferentialAction::Cascade,
        Some(OnDelete::SetNull) => ReferentialAction::SetNull,
        Some(_) => return Err(Unknown(UnknownPart::OnDelete)),
    };

    Ok(key.on_delete(action))
}

fn create_index(index: &CreateIndex) -> Index {
    let lowered = Index::new(
        text(&index.name),
        table(&index.table),
        untyped(&index.columns),
    );

    match index.unique {
        true => lowered.unique(),
        false => lowered,
    }
}

/// `columns` as the parts of a key, whose types the steps before tell.
fn untyped(columns: &[LitStr]) -> impl Iterator<Item = IndexColumn> {
    columns
        .iter()
        .map(|column| IndexColumn::untyped(text(column)))
}

fn type_change(
    change: &rupa_schema_syntax::TypeChange,
    types: &Types<'_>,
) -> Result<TypeChange, Unknown> {
    use rupa_schema_syntax::TypeChange::{
        AddField, AddValue, ChangeField, DropField, RenameField, RenameValue,
    };

    Ok(match change {
        AddValue {
            value, position, ..
        } => TypeChange::AddValue {
            value: text(value),
            position: match position {
                Position::Last => ValuePosition::Last,
                Position::Before(label) => ValuePosition::Before(text(label)),
                Position::After(label) => ValuePosition::After(text(label)),
                _ => return Err(Unknown(UnknownPart::Position)),
            },
        },
        RenameValue { from, to, .. } => TypeChange::RenameValue {
            from: text(from),
            to: text(to),
        },
        AddField { name, ty, .. } => TypeChange::AddAttribute {
            name: text(name),
            ty: types.column_type(ty)?,
        },
        RenameField { from, to, .. } => TypeChange::RenameAttribute {
            from: text(from),
            to: text(to),
        },
        DropField(name) => TypeChange::DropAttribute { name: text(name) },
        ChangeField { name, ty, .. } => TypeChange::AlterAttribute {
            name: text(name),
            ty: types.column_type(ty)?,
        },
        _ => return Err(Unknown(UnknownPart::TypeChange)),
    })
}
