//! What one statement of SQL changes, whatever the engine that runs it.

use super::super::names::Qualified;
use super::super::parts::{KeyKind, Value};
use super::super::types::Drops;
use super::reader::{Former, Function};
use super::whole::{CopiedTable, IndexKey, TableChange};
use crate::{DatabaseIndexPart, DatabaseReferentialAction, Supplied};

/// What PostgreSQL calls a `NOT NULL` constraint without a name at its end.
pub(super) const NOT_NULL: &str = "not_null";

/// What a statement does to the schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum Change {
    /// Nothing the schema so far holds.
    Nothing,
    /// Runs a query, which changes only what the functions it calls do.
    Query(Called),
    /// Changes rows, and what the functions it calls do.
    Data(Called),
    /// It can't be read, so it may change anything.
    Unreadable,
    /// It may change what names without a schema stand for until the
    /// migration ends, and, if it can't be read either, anything else.
    SearchPath,
    CreateTable(NewTable),
    CopyTable(CopiedTable),
    DropTables(Drop),
    AlterTable(AlterTable),
    /// Changes a table at once, as MySQL does.
    Table(TableChange),
    /// Renames tables or views, one after the other, though a temporary table
    /// hides them.
    RenameTables(Vec<(Qualified, Qualified)>),
    CreateIndex(NewIndex),
    DropIndexes(Drop),
    RenameIndex(Rename),
    CreateType(NewType),
    AlterType {
        name: Qualified,
        change: TypeEdit,
    },
    DropTypes(Drop),
    Comment {
        on: Commented,
        text: Option<String>,
    },
    /// Creates a relation a schema doesn't hold: a view, a sequence, or in
    /// the schema of temporary ones any other.
    CreateAside {
        name: Qualified,
        /// What the query that fills it calls.
        called: Called,
    },
    /// Drops relations a schema doesn't hold.
    DropAsides(Drop),
    /// Drops sequences, which a default may name.
    DropSequences(Drop),
    /// Renames or moves one.
    RenameAside(Rename),
    /// Creates a function, which `CASCADE` may take along with what it names.
    CreateFunction(Function),
    /// Drops something that a default or another expression may name, and
    /// whatever does.
    DropNamed(Vec<String>),
    /// Renames or moves something an expression may name.
    RenameNamed(Former),
    /// Drops these schemas, with all they hold.
    DropSchemas(Vec<String>),
    /// Renames a schema.
    RenameSchema {
        name: String,
        to: String,
    },
    /// Creates a schema, which may be the one the user's names go to.
    CreateSchema,
}

/// What a query calls.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum Called {
    /// Only what has the name of one of PostgreSQL's own functions that change
    /// no schema.
    BuiltIn(Vec<&'static str>),
    /// Something else too, which may change one.
    Unknown,
}

impl Called {
    pub(super) const fn nothing() -> Self {
        Self::BuiltIn(Vec::new())
    }
}

/// Names to drop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct Drop {
    pub(super) names: Vec<Qualified>,
    pub(super) if_exists: bool,
    pub(super) drops: Drops,
}

/// A name to change.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct Rename {
    pub(super) name: Qualified,
    pub(super) to: NewName,
    pub(super) if_exists: bool,
}

/// What a table, type or index is called next.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum NewName {
    /// It gets this name in the schema it is in.
    Name(String),
    /// It keeps its name in this schema.
    Schema(String),
}

/// A table to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct NewTable {
    pub(super) name: Qualified,
    pub(super) if_not_exists: bool,
    pub(super) columns: Vec<NewColumn>,
    /// The keys and checks, those of columns too, in the order written.
    pub(super) keys: Vec<NewKey>,
    pub(super) comment: Option<String>,
    pub(super) docs: Option<String>,
}

/// A column to add, the field of a composite type, or a domain's base.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct NewColumn {
    pub(super) name: String,
    pub(super) ty: DataType,
    pub(super) nullable: bool,
    pub(super) supplied: Option<Supplied>,
    pub(super) value: Value,
    pub(super) comment: Option<String>,
    pub(super) docs: Option<String>,
}

/// A type as a statement writes it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct DataType {
    pub(super) base: BaseType,
    pub(super) array: bool,
}

/// What a type is, or holds an array of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum BaseType {
    /// One of the engine's, as its catalog spells it.
    BuiltIn(String),
    /// One with a name, and the arguments after it if there are any.
    Named { name: Qualified, arguments: String },
}

/// A key, a check or another rule of a table to add.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct NewKey {
    pub(super) name: Option<String>,
    pub(super) columns: Vec<String>,
    /// The columns its index holds beside the key.
    pub(super) included: Vec<String>,
    pub(super) rule: Rule,
    /// What else sets two keys over the same columns apart.
    pub(super) timing: Timing,
}

/// What a key or check asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum Rule {
    Primary,
    Unique,
    /// `EXCLUDE`, with the key and the condition of its index.
    Exclusion {
        parts: Vec<NewPart>,
        predicate: Option<String>,
    },
    /// `CHECK`, with its expression.
    Check(String),
    Foreign(References),
    /// An index of MySQL, where a unique key is no more than one.
    Indexed(IndexKey),
    /// The key of an index that exists.
    Index {
        name: String,
        /// Whether it is the primary key or a unique one.
        kind: KeyKind,
    },
    /// `NOT NULL` as a constraint of the table.
    NotNull,
}

impl Rule {
    /// Whether an index enforces it.
    pub(super) const fn has_index(&self) -> bool {
        matches!(
            self,
            Self::Primary | Self::Unique | Self::Exclusion { .. } | Self::Index { .. }
        )
    }
}

/// What a foreign key references.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct References {
    pub(super) table: Qualified,
    /// The columns; empty for the primary key of the table.
    pub(super) columns: Vec<String>,
    pub(super) on_delete: DatabaseReferentialAction,
    pub(super) on_update: DatabaseReferentialAction,
    /// What MySQL calls the index it makes for the key, if the key has no name
    /// of its own.
    pub(super) index: Option<String>,
}

/// When a key is checked, and whether it takes two `NULL`s as equal.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(in crate::fold) struct Timing {
    pub(super) deferrable: bool,
    pub(super) deferred: bool,
    pub(super) nulls_equal: bool,
}

/// An index to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct NewIndex {
    pub(super) name: Option<String>,
    pub(super) table: Qualified,
    pub(super) unique: bool,
    pub(super) if_not_exists: bool,
    pub(super) parts: Vec<NewPart>,
    pub(super) included: Vec<String>,
    pub(super) predicate: Option<String>,
}

/// A part of the key of an index.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct NewPart {
    pub(super) part: DatabaseIndexPart,
    /// What the engine calls it in the name of an unnamed index, if rupa can
    /// tell.
    pub(super) label: Option<String>,
    /// Whether it is a column in quotes that SQLite takes for a string if the
    /// table has none of that name.
    pub(super) may_be_text: bool,
}

/// The clauses of an `ALTER TABLE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct AlterTable {
    pub(super) name: Qualified,
    pub(super) if_exists: bool,
    /// In the order the engine runs them.
    pub(super) edits: Vec<TableEdit>,
}

/// One clause of an `ALTER TABLE`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum TableEdit {
    AddColumn {
        column: NewColumn,
        /// The keys that are only added if the column is.
        keys: Vec<NewKey>,
        if_not_exists: bool,
    },
    DropColumn {
        name: String,
        if_exists: bool,
        drops: Drops,
    },
    RenameColumn {
        from: String,
        to: String,
    },
    AlterColumn {
        name: String,
        edit: ColumnEdit,
    },
    /// Adds keys, several only if one column is written with them: PostgreSQL
    /// makes one of those over the same columns.
    AddKeys(Vec<NewKey>),
    DropConstraint {
        name: String,
        if_exists: bool,
        drops: Drops,
    },
    RenameConstraint {
        from: String,
        to: String,
    },
    Rename(NewName),
}

/// A change of one column, or of a domain.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum ColumnEdit {
    Type(DataType),
    Nullable(bool),
    /// How it is supplied from now on.
    Supplied(Option<Supplied>, Value),
    /// It is no longer supplied this way.
    Unsupplied(Supplied),
}

/// A type to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct NewType {
    pub(super) name: Qualified,
    pub(super) body: NewBody,
    pub(super) docs: Option<String>,
}

/// What a type to create is made of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum NewBody {
    Enum(Vec<String>),
    Composite(Vec<NewColumn>),
    Domain {
        base: NewColumn,
        /// What its `NOT NULL` was named.
        not_null: Option<String>,
    },
    /// A range or base type.
    Other,
}

/// A change of a type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum TypeEdit {
    AddValue {
        label: String,
        place: NewPlace,
        if_not_exists: bool,
    },
    RenameValue {
        from: String,
        to: String,
    },
    RenameField {
        from: String,
        to: String,
    },
    Fields(Vec<FieldEdit>),
    Rename(NewName),
    /// A change of a domain.
    Domain(ColumnEdit),
    DomainConstraint(DomainConstraint),
}

/// A change of the constraints of a domain, of which only `NOT NULL` is part
/// of the schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum DomainConstraint {
    /// Adds `NOT NULL`, which may have a name.
    NotNull(Option<String>),
    Rename {
        from: String,
        to: String,
    },
    Drop(String),
}

/// Where a new label goes among the others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum NewPlace {
    Last,
    Before(String),
    After(String),
}

/// A change of a field of a composite type.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum FieldEdit {
    Add(NewColumn),
    Drop { name: String, if_exists: bool },
    Type(NewColumn),
}

/// What a comment is on.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum Commented {
    Table(Qualified),
    Column { of: Qualified, name: String },
    Type(Qualified),
}
