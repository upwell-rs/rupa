//! What the schema so far is made of: tables, columns, constraints and
//! types, each with the migration that made it.

use std::slice;

use rupa_core::DialectId;
use rupa_core::schema::{ColumnType, ConstraintKind};

use super::bits::LabelBits;
use super::carried::SetName;
use super::graves::Graves;
use super::index::IndexState;
use super::label_bit::Kept;
use super::names::{Name, Qualified, Space};
use crate::{DatabaseColumn, DatabaseColumnType, DatabaseForeignKey, Engine, quote};

/// Which migration made something, and in which epoch.
#[derive(Debug, Clone)]
pub(super) struct Made<M> {
    pub(super) by: M,
    pub(super) since: u32,
}

/// A label of an enum and who made it.
#[derive(Debug, Clone)]
pub(super) struct LabelState<M> {
    pub(super) made: Made<M>,
    pub(super) name: String,
}

/// A table.
#[derive(Debug, Clone)]
pub(super) struct TableState<M> {
    pub(super) made: Made<M>,
    pub(super) schema: Option<String>,
    pub(super) name: String,
    pub(super) columns: Vec<ColumnState<M>>,
    pub(super) foreign_keys: Vec<ForeignKeyState<M>>,
    pub(super) constraints: Vec<ConstraintState<M>>,
    pub(super) indexes: Vec<IndexState<M>>,
    pub(super) comment: Option<String>,
    /// The `--` lines above the table.
    pub(super) docs: Option<String>,
    /// The columns and constraints that are gone, and on MySQL the indexes.
    pub(super) graves: Graves<M>,
}

/// A column of a table, or a field of a composite type.
#[derive(Debug, Clone)]
pub(super) struct ColumnState<M> {
    pub(super) made: Made<M>,
    pub(super) origin: Origin,
    /// The column, whose nullability and value are its own: what a domain
    /// adds to them is worked out at the end.
    pub(super) column: DatabaseColumn,
    pub(super) uses: Option<TypeUse>,
    /// The bits of the sets the column holds, if their enum has no name or the
    /// column let go of it.
    pub(super) bits: Option<LabelBits>,
    /// The names its sets had before.
    pub(super) former: Vec<SetName>,
    pub(super) value: Value,
    /// The sequences PostgreSQL made for a `serial` or identity column, which
    /// lie in the schema of its table and go where it goes. That of an
    /// identity is the last.
    pub(super) sequences: Vec<String>,
}

/// Who says which type a column is of.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Origin {
    /// A plan step, so that one of an enum with a name is known as that.
    Step,
    /// SQL, which on MySQL only lists the labels.
    Sql,
    /// The migrations that the snapshot whose SQL made the column covers. A
    /// step isn't refused for it.
    Covered,
}

/// What SQL says of the value of a column that is left out.
#[derive(Debug, Clone, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "schema"),
    expect(dead_code, reason = "only SQL makes some of them")
)]
pub(super) enum Value {
    /// A plan step made the column, so SQL says nothing. The default may be an
    /// expression all the same.
    Planned(Option<&'static str>),
    /// Nothing, though SQL made the column.
    Unsaid,
    /// The next value of a sequence of the column's own, as of a `serial`.
    Sequence,
    /// It is `NULL`, whatever the default of the column's domain is.
    Null,
    /// The expression of its default or of the generated column.
    Expression(String),
}

impl<M> ColumnState<M> {
    /// The type the column is a value of, if it is of one with a name.
    pub(super) fn own_type(&self) -> Option<&TypeUse> {
        self.uses.as_ref().filter(|used| used.form == Form::One)
    }
}

/// The type a column or field is of, or holds an array or a set of.
#[derive(Debug, Clone)]
pub(super) struct TypeUse {
    pub(super) ty: Qualified,
    pub(super) form: Form,
    /// How the plan step that made the column writes it; `None` if SQL did.
    pub(super) written: Option<Written>,
    /// The labels the column takes, if the type is an enum. MySQL's column
    /// lists them itself, so they may differ from the type's.
    pub(super) labels: Vec<String>,
    /// The bits stored sets have from the enums that had the name before.
    pub(super) kept: Kept,
}

/// A column as a plan step writes it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Written {
    /// The name the step gives it.
    pub(super) column: &'static str,
    pub(super) ty: ColumnType,
}

/// How a column uses a type.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Form {
    /// A value of it.
    One,
    /// An array of it.
    Array,
    /// A set of the enum, which PostgreSQL keeps in a type of its own.
    Set,
}

/// A key or check of a table, and the columns it names.
#[derive(Debug, Clone)]
pub(super) struct ConstraintState<M> {
    pub(super) made: Made<M>,
    /// `None` for a primary key outside PostgreSQL, and for a unique column
    /// on SQLite, which names none.
    pub(super) name: Option<String>,
    pub(super) kind: KeyKind,
    pub(super) columns: Vec<String>,
    /// The columns the index of a key holds beside it.
    pub(super) included: Vec<String>,
    /// The expression of a check.
    pub(super) text: Option<String>,
}

/// A foreign key of a table.
#[derive(Debug, Clone)]
pub(super) struct ForeignKeyState<M> {
    pub(super) made: Made<M>,
    pub(super) key: DatabaseForeignKey,
}

/// What a constraint is. Foreign keys are kept apart.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[cfg_attr(
    not(feature = "schema"),
    expect(dead_code, reason = "only SQL makes some of them")
)]
pub(super) enum KeyKind {
    /// The primary key.
    Primary,
    /// A `UNIQUE` constraint.
    Unique,
    /// A `CHECK` constraint.
    Check,
    /// An `EXCLUDE` constraint, whose index is one of the table's too.
    Exclusion,
    /// A `NOT NULL` with a name, which PostgreSQL keeps since 18.
    NotNull,
}

impl KeyKind {
    /// Whether an index of the constraint's name enforces it.
    pub(super) const fn is_indexed(self) -> bool {
        !matches!(self, Self::Check | Self::NotNull)
    }
}

impl From<ConstraintKind> for KeyKind {
    fn from(kind: ConstraintKind) -> Self {
        match kind {
            ConstraintKind::Check => Self::Check,
            ConstraintKind::Unique => Self::Unique,
        }
    }
}

/// A type a step made.
#[derive(Debug, Clone)]
pub(super) struct TypeState<M> {
    pub(super) made: Made<M>,
    pub(super) ty: Qualified,
    pub(super) body: TypeBody<M>,
    pub(super) comment: Option<String>,
    /// The `--` lines above the type.
    pub(super) docs: Option<String>,
    /// What the `NOT NULL` of a domain is named, if a script said so.
    #[cfg_attr(
        not(feature = "schema"),
        expect(dead_code, reason = "only SQL names it")
    )]
    pub(super) not_null: Option<String>,
    /// The labels or fields that are gone.
    pub(super) graves: Graves<M>,
}

/// What a type is made of.
#[derive(Debug, Clone)]
#[cfg_attr(
    not(feature = "schema"),
    expect(dead_code, reason = "only SQL makes some of them")
)]
pub(super) enum TypeBody<M> {
    /// An enum's labels, in order.
    Enum(Vec<LabelState<M>>),
    /// A composite's fields, in order.
    Composite(Vec<ColumnState<M>>),
    /// The base of a domain, with what the domain adds.
    Domain(Box<ColumnState<M>>),
    /// A range or base type, of which only the name is known.
    Other,
}

impl<M> TypeBody<M> {
    /// The fields of a composite, or the base of a domain.
    pub(super) fn fields(&self) -> &[ColumnState<M>] {
        match self {
            Self::Composite(fields) => fields,
            Self::Domain(base) => slice::from_ref(base),
            Self::Enum(_) | Self::Other => &[],
        }
    }

    /// The fields, to change them.
    pub(super) fn fields_mut(&mut self) -> &mut [ColumnState<M>] {
        match self {
            Self::Composite(fields) => fields,
            Self::Domain(base) => slice::from_mut(base),
            Self::Enum(_) | Self::Other => &mut [],
        }
    }
}

impl<M> ColumnState<M> {
    /// Whether the column lists exactly `labels`, and no step tells of which
    /// enum they are.
    pub(super) fn lists(&self, labels: &[&str]) -> bool {
        let (DatabaseColumnType::Enum(own) | DatabaseColumnType::Set(own)) = &self.column.ty else {
            return false;
        };

        self.origin == Origin::Sql && self.uses.is_none() && own.iter().eq(labels)
    }

    /// Whether SQL made the column and only says that it holds text, if it
    /// says so much.
    pub(super) const fn is_plain_text(&self) -> bool {
        matches!(self.origin, Origin::Sql)
            && self.uses.is_none()
            && matches!(
                self.column.ty,
                DatabaseColumnType::Unknown
                    | DatabaseColumnType::Known(ColumnType::Text | ColumnType::VarChar(_))
            )
    }

    /// Whether SQL made the column as `engine` keeps one of the use `used`,
    /// without saying of which enum it is.
    pub(super) fn may_be_of(&self, engine: Engine, used: &TypeUse) -> bool {
        let fits = match (&self.column.ty, used.form) {
            (DatabaseColumnType::Enum(labels), Form::One)
            | (DatabaseColumnType::Set(labels), Form::Set) => *labels == used.labels,
            (DatabaseColumnType::Known(ColumnType::Int | ColumnType::BigInt), Form::Set) => {
                engine == Engine::Sqlite
            }
            (DatabaseColumnType::Unknown, Form::Set) => {
                engine == Engine::Postgres && self.column.declared == "bit(64)"
            }
            (_, Form::One) => engine == Engine::Sqlite && self.is_plain_text(),
            _ => false,
        };

        fits && self.origin == Origin::Sql && self.uses.is_none()
    }

    pub(super) fn rename(&mut self, to: &str) {
        to.clone_into(&mut self.column.name);
    }
}

/// Gives the named type that `ty` is, or is an array of, the name `to`.
pub(super) fn retype(ty: &mut DatabaseColumnType, to: &Qualified) {
    match ty {
        DatabaseColumnType::Named { schema, name } => {
            schema.clone_from(&to.schema);
            name.clone_from(&to.name);
        }
        DatabaseColumnType::Array(element) => retype(element, to),
        _ => {}
    }
}

/// Gives the enum or set that `ty` is the labels `to`.
pub(super) fn relabel(ty: &mut DatabaseColumnType, to: &[String]) {
    if let DatabaseColumnType::Enum(labels) | DatabaseColumnType::Set(labels) = ty {
        to.clone_into(labels);
    }
}

impl<M> TableState<M> {
    pub(super) fn name(&self) -> Name<'_> {
        Name {
            space: Space::Table,
            schema: self.schema.as_deref(),
            name: &self.name,
        }
    }

    /// The columns of the primary key.
    pub(super) fn primary_key(&self) -> &[String] {
        self.constraints
            .iter()
            .find(|own| own.kind == KeyKind::Primary)
            .map_or(&[], |own| &own.columns)
    }

    /// Whether a check of the column `column` names all of `labels`, of which
    /// there is one. SQLite takes them in double quotes too.
    pub(super) fn checks(&self, column: &str, labels: &[&str]) -> bool {
        let listed = |text: &str| {
            labels.iter().all(|label| {
                text.contains(&quote::literal(label, DialectId::Sqlite))
                    || text.contains(&quote::identifier(label, DialectId::Sqlite))
            })
        };

        !labels.is_empty()
            && self.constraints.iter().any(|own| {
                own.columns.iter().any(|own| own == column)
                    && own.text.as_deref().is_some_and(listed)
            })
    }

    /// The sequences of its columns.
    pub(super) fn sequences(&self) -> impl Iterator<Item = &str> {
        self.columns
            .iter()
            .flat_map(|column| &column.sequences)
            .map(String::as_str)
    }

    /// The name of an index of the table where indexes belong to a schema.
    pub(super) fn index_name<'n>(&'n self, name: &'n str) -> Name<'n> {
        Name {
            space: Space::Index,
            name,
            ..self.name()
        }
    }
}

impl<M> TypeState<M> {
    pub(super) fn name(&self) -> Name<'_> {
        self.ty.ty()
    }

    pub(super) const fn is_composite(&self) -> bool {
        matches!(self.body, TypeBody::Composite(_))
    }
}
