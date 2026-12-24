//! The steps of a migration, each one operation of its plan.

use syn::{DeriveInput, LitStr};

use crate::column::Column;
use crate::name::ObjectName;
use crate::ty::ColumnType;

/// One operation of the plan.
#[non_exhaustive]
pub enum Step {
    /// `create_table "t" { .. }`.
    CreateTable(CreateTable),
    /// `drop_table "t";`.
    DropTable(ObjectName),
    /// `rename_table "t" to "u";`.
    #[non_exhaustive]
    RenameTable {
        /// The table.
        table: ObjectName,
        /// Its new name, in the same schema.
        to: LitStr,
    },
    /// `#[comment = ".."]` on an `alter_table`.
    #[non_exhaustive]
    CommentTable {
        /// The table.
        table: ObjectName,
        /// Its comment.
        comment: LitStr,
    },
    /// `add name: type;` in an `alter_table`.
    #[non_exhaustive]
    AddColumn {
        /// The table.
        table: ObjectName,
        /// The column.
        column: Box<Column>,
    },
    /// `drop name;` in an `alter_table`.
    #[non_exhaustive]
    DropColumn {
        /// The table.
        table: ObjectName,
        /// The column's name.
        column: LitStr,
    },
    /// `rename name to name;` in an `alter_table`.
    #[non_exhaustive]
    RenameColumn {
        /// The table.
        table: ObjectName,
        /// The column's name.
        from: LitStr,
        /// Its new name.
        to: LitStr,
    },
    /// `create_index` or `create_unique_index "i" on "t" (a, b);`.
    CreateIndex(CreateIndex),
    /// `drop_index "i" on "t";`.
    #[non_exhaustive]
    DropIndex {
        /// The index's name.
        name: LitStr,
        /// Its table.
        table: ObjectName,
    },
    /// `add_unique "u" on "t" (a, b);`.
    #[non_exhaustive]
    AddUnique {
        /// The constraint's name.
        name: LitStr,
        /// Its table.
        table: ObjectName,
        /// The columns' names.
        columns: Vec<LitStr>,
    },
    /// `create_type "t" enum T { .. }` or `create_type "t" struct T { .. }`.
    CreateType(Box<CreateType>),
    /// A step of an `alter_type "t" { .. }`.
    #[non_exhaustive]
    AlterType {
        /// The type.
        ty: ObjectName,
        /// What changes.
        change: Box<TypeChange>,
    },
    /// `rename_type enum "t" to "u";`.
    #[non_exhaustive]
    RenameType {
        /// The type.
        ty: ObjectName,
        /// What it is.
        kind: TypeKind,
        /// Its new name, in the same schema.
        to: LitStr,
    },
    /// `drop_type enum "t";`.
    #[non_exhaustive]
    DropType {
        /// The type.
        ty: ObjectName,
        /// What it is.
        kind: TypeKind,
    },
    /// `sql "..";`.
    Sql(LitStr),
    /// The end of a transaction, where a `transaction` block starts or ends.
    /// It is between two steps, never first, last or beside another one.
    Commit,
}

/// A table to create.
#[non_exhaustive]
pub struct CreateTable {
    /// The table's name.
    pub name: ObjectName,
    /// Its comment.
    pub comment: Option<LitStr>,
    /// Its columns, in their order. Those with [`Column::key`] are the
    /// primary key.
    pub columns: Vec<Column>,
}

/// An index to create.
#[non_exhaustive]
pub struct CreateIndex {
    /// The index's name.
    pub name: LitStr,
    /// Its table.
    pub table: ObjectName,
    /// The columns' names.
    pub columns: Vec<LitStr>,
    /// Whether it is unique.
    pub unique: bool,
}

/// A type to create.
#[non_exhaustive]
pub struct CreateType {
    /// The type's name.
    pub name: ObjectName,
    /// The Rust type, with the name in its `#[enum_value(..)]` or
    /// `#[composite(..)]`, and without the attributes for generated code.
    pub item: DeriveInput,
    /// What it declares.
    pub created: Created,
}

/// What a created type declares.
#[non_exhaustive]
pub enum Created {
    /// The labels of an enum, with the bit of each in an `EnumSet`.
    Enum(Vec<(String, i64)>),
    /// The fields of a composite.
    Composite(Vec<(String, ColumnType)>),
}

/// What a type of the database is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[non_exhaustive]
pub enum TypeKind {
    /// An enum.
    Enum,
    /// A composite, written `struct`.
    Composite,
}

/// A change of a type.
#[non_exhaustive]
pub enum TypeChange {
    /// `add value "v";`.
    #[non_exhaustive]
    AddValue {
        /// The label.
        value: LitStr,
        /// Where among the others.
        position: Position,
    },
    /// `rename value "v" to "w";`.
    #[non_exhaustive]
    RenameValue {
        /// The label.
        from: LitStr,
        /// The new one.
        to: LitStr,
    },
    /// `add name: Option<type>;`.
    #[non_exhaustive]
    AddField {
        /// The field's name.
        name: LitStr,
        /// Its type.
        ty: ColumnType,
    },
    /// `rename name to name;`.
    #[non_exhaustive]
    RenameField {
        /// The field's name.
        from: LitStr,
        /// Its new name.
        to: LitStr,
    },
    /// `drop name;`.
    DropField(LitStr),
    /// `change name: Option<type>;`.
    #[non_exhaustive]
    ChangeField {
        /// The field's name.
        name: LitStr,
        /// Its new type.
        ty: ColumnType,
    },
}

/// Where a new label goes.
#[non_exhaustive]
pub enum Position {
    /// After the others.
    Last,
    /// Before the label.
    Before(LitStr),
    /// After the label.
    After(LitStr),
}
