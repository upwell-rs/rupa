//! The schema so far: what earlier steps created and who created it, what
//! they dropped or renamed, and how certain each of those is.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ColumnType, ConstraintKind, TypeRef};

use super::graves::{End, Graves};
use super::indexes::IndexState;
use super::names::{self, Name, Space};
use super::strays::Stray;
use super::{FoldErrorKind, SchemaObject};
use crate::{DatabaseColumn, DatabaseForeignKey, Engine};

/// The schema the steps folded so far leave behind, in which the next step
/// is checked. `M` names the migration of a step.
///
/// A step whose changes can't be read makes everything known so far
/// uncertain: it starts a new epoch. What an earlier epoch knows is never an
/// error, and a name no step created is only reported in the first epoch.
#[derive(Debug, Clone)]
pub(crate) struct Context<M> {
    pub(super) engine: Engine,
    pub(super) mode: Mode,
    pub(super) epoch: u32,
    pub(super) tables: Vec<TableState<M>>,
    pub(super) types: Vec<TypeState<M>>,
    /// The columns steps added to tables no step made.
    pub(super) strays: Vec<Stray<M>>,
    /// The tables and types that are gone, and outside MySQL the indexes.
    pub(super) graves: Graves<M>,
    /// The names the steps used that no earlier step created, each once,
    /// since the caller last took them.
    pub(crate) unknown: Vec<SchemaObject>,
}

/// What a fold is for, which decides what it does with what it can't
/// know.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Mode {
    /// Checking migrations before they run: a SQL or native step makes what
    /// it may change uncertain, and a name no step made is noted.
    Check,
    /// Building the schema: a SQL or native step, or a name no step made,
    /// is refused.
    Fold,
}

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
    pub(super) name: &'static str,
}

/// A table.
#[derive(Debug, Clone)]
pub(super) struct TableState<M> {
    pub(super) made: Made<M>,
    pub(super) schema: Option<String>,
    pub(super) name: String,
    pub(super) columns: Vec<ColumnState<M>>,
    pub(super) primary_key: Vec<String>,
    pub(super) foreign_keys: Vec<DatabaseForeignKey>,
    pub(super) constraints: Vec<ConstraintState<M>>,
    pub(super) indexes: Vec<IndexState<M>>,
    pub(super) comment: Option<String>,
    /// The columns and constraints that are gone, and on MySQL the indexes.
    pub(super) graves: Graves<M>,
}

/// A column of a table, or a field of a composite type.
#[derive(Debug, Clone)]
pub(super) struct ColumnState<M> {
    pub(super) made: Made<M>,
    pub(super) column: DatabaseColumn,
    pub(super) uses: Option<TypeUse>,
}

/// The type a column or field is of, or holds an array or a set of.
#[derive(Debug, Clone)]
pub(super) struct TypeUse {
    pub(super) ty: TypeRef,
    pub(super) form: Form,
    /// The name of the column.
    pub(super) column: &'static str,
    /// The type as the column's step writes it.
    pub(super) written: ColumnType,
    /// The labels the column takes, if the type is an enum. MySQL's column
    /// lists them itself, so they may differ from the type's.
    pub(super) labels: Vec<&'static str>,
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

/// A `CHECK` or `UNIQUE` constraint, and the columns it names.
#[derive(Debug, Clone)]
pub(super) struct ConstraintState<M> {
    pub(super) made: Made<M>,
    /// `None` for a unique column on SQLite, which names none.
    pub(super) name: Option<String>,
    pub(super) kind: ConstraintKind,
    pub(super) columns: Vec<String>,
}

/// An enum or a composite type.
#[derive(Debug, Clone)]
pub(super) struct TypeState<M> {
    pub(super) made: Made<M>,
    pub(super) ty: TypeRef,
    pub(super) body: TypeBody<M>,
    /// The labels or fields that are gone.
    pub(super) graves: Graves<M>,
}

/// What a type is made of.
#[derive(Debug, Clone)]
pub(super) enum TypeBody<M> {
    /// An enum's labels, in order.
    Enum(Vec<LabelState<M>>),
    /// A composite's fields, in order.
    Composite(Vec<ColumnState<M>>),
}

/// What a name belongs to: where it is unique, and what is told of it.
#[derive(Debug, Clone, Copy)]
pub(super) enum Scope<'n> {
    /// The database: tables and types.
    Database,
    /// The database too, for an index a step names with this table.
    Indexes(&'n str),
    /// The table at a position.
    Table(usize),
    /// The type at a position.
    Type(usize),
}

impl<M> ColumnState<M> {
    pub(super) fn rename(&mut self, to: &'static str) {
        to.clone_into(&mut self.column.name);

        if let Some(used) = &mut self.uses {
            used.column = to;
        }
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
        Name {
            space: Space::Type,
            schema: self.ty.schema,
            name: self.ty.name,
        }
    }
}

impl<M: Clone> Context<M> {
    /// An empty schema of `engine`, folded for `mode`.
    pub(crate) const fn new(engine: Engine, mode: Mode) -> Self {
        Self {
            engine,
            mode,
            epoch: 0,
            tables: Vec::new(),
            types: Vec::new(),
            strays: Vec::new(),
            graves: Graves::new(),
            unknown: Vec::new(),
        }
    }

    /// `by`'s mark on what it makes now.
    pub(super) fn made(&self, by: &M) -> Made<M> {
        Made {
            by: by.clone(),
            since: self.epoch,
        }
    }

    /// How `by` ends what it drops or renames now.
    pub(super) fn end(&self, by: &M, renamed: Option<&str>) -> Option<End<M>> {
        Some(End {
            by: by.clone(),
            since: self.epoch,
            renamed: renamed.map(str::to_owned),
        })
    }

    /// How `by` ends something of mark `made` along with what it drops;
    /// `None` if that may not have been part of it.
    pub(super) fn dropped_along(&self, by: &M, made: &Made<M>) -> Option<End<M>> {
        self.end(by, None).filter(|_| made.certain(self.epoch))
    }

    /// Whether `a` and `b` are one name of `space`.
    pub(super) fn same(&self, space: Space, a: &str, b: &str) -> bool {
        names::same(self.engine, space, a, b)
    }

    /// The table `name` names.
    pub(super) fn find_table(&self, name: Name<'_>) -> Option<usize> {
        self.tables
            .iter()
            .position(|table| table.name().is(self.engine, name))
    }

    /// The type `name` names.
    pub(super) fn find_type(&self, name: Name<'_>) -> Option<usize> {
        self.types
            .iter()
            .position(|ty| ty.name().is(self.engine, name))
    }

    /// The live table a step changes, refusing one a certain step dropped or
    /// renamed; `None` for one no step made, noted as unknown.
    pub(super) fn table(&mut self, table: TableRef) -> Result<Option<usize>, FoldErrorKind<M>> {
        let name = table.into();

        self.touch(name);
        self.resolve(self.find_table(name), Scope::Database, name)
    }

    /// The live type a step changes, as [`table`](Self::table) finds a table.
    pub(super) fn ty(&mut self, ty: TypeRef) -> Result<Option<usize>, FoldErrorKind<M>> {
        let name = ty.into();

        self.touch(name);
        self.resolve(self.find_type(name), Scope::Database, name)
    }

    /// The position of column `name` of table `at`, as
    /// [`table`](Self::table) finds a table.
    pub(super) fn column(
        &mut self,
        at: usize,
        name: &str,
    ) -> Result<Option<usize>, FoldErrorKind<M>> {
        self.resolve(
            self.find_column(at, name),
            Scope::Table(at),
            Name::member(Space::Column, name),
        )
    }

    /// The position of column `name` of table `at`, if it lives.
    pub(super) fn find_column(&self, at: usize, name: &str) -> Option<usize> {
        self.tables[at]
            .columns
            .iter()
            .position(|state| self.same(Space::Column, &state.column.name, name))
    }

    /// `found`, or else why a step can't use `name`: a certain step dropped
    /// or renamed it, or, when building a schema, no step made it. One that
    /// an uncertain step may have made again, or that may be known under
    /// another name, is `None`, and so is one no step made when checking,
    /// which is noted as unknown in the first epoch.
    pub(super) fn resolve<T>(
        &mut self,
        found: Option<T>,
        scope: Scope<'_>,
        name: Name<'_>,
    ) -> Result<Option<T>, FoldErrorKind<M>> {
        if found.is_some() {
            return Ok(found);
        }

        let aliased = !matches!(scope, Scope::Table(_) | Scope::Type(_)) && self.aliased(name);
        let graves = self.graves(scope);
        let gone = graves.find(self.engine, name);
        let surprising = gone.is_none() && !aliased && !graves.partial && self.epoch == 0;

        match gone.flatten() {
            Some(end) if end.since == self.epoch && !aliased => {
                Err(end.refuse(self.object(scope, name)))
            }
            _ if self.mode == Mode::Fold => Err(FoldErrorKind::Unknown {
                object: self.object(scope, name),
            }),
            _ => {
                if surprising {
                    let object = self.object(scope, name);

                    if !self.unknown.contains(&object) {
                        self.unknown.push(object);
                    }
                }

                Ok(None)
            }
        }
    }

    /// Refuses to make `name` again while a certain step's `existing` one
    /// lives.
    pub(super) fn fresh(
        &self,
        existing: Option<&Made<M>>,
        scope: Scope<'_>,
        name: Name<'_>,
    ) -> Result<(), FoldErrorKind<M>> {
        match existing {
            Some(made) if made.certain(self.epoch) => Err(FoldErrorKind::Exists {
                object: self.object(scope, name),
                by: made.by.clone(),
            }),
            _ => Ok(()),
        }
    }

    /// Records how `name` went; `None` if something may still hold it.
    pub(super) fn bury(&mut self, scope: Scope<'_>, name: Name<'_>, end: Option<End<M>>) {
        let engine = self.engine;

        self.graves_mut(scope).bury(engine, name, end);
    }

    /// Forgets that `name` was gone, since it exists again.
    pub(super) fn unbury(&mut self, scope: Scope<'_>, name: Name<'_>) {
        let engine = self.engine;

        self.graves_mut(scope).unbury(engine, name);
    }

    fn graves(&self, scope: Scope<'_>) -> &Graves<M> {
        match scope {
            Scope::Database | Scope::Indexes(_) => &self.graves,
            Scope::Table(at) => &self.tables[at].graves,
            Scope::Type(at) => &self.types[at].graves,
        }
    }

    fn graves_mut(&mut self, scope: Scope<'_>) -> &mut Graves<M> {
        match scope {
            Scope::Database | Scope::Indexes(_) => &mut self.graves,
            Scope::Table(at) => &mut self.tables[at].graves,
            Scope::Type(at) => &mut self.types[at].graves,
        }
    }

    /// What `name` names, for an error or a warning.
    pub(super) fn object(&self, scope: Scope<'_>, name: Name<'_>) -> SchemaObject {
        let schema = name.schema.map(str::to_owned);
        let owner = match scope {
            Scope::Database => String::new(),
            Scope::Indexes(table) => table.to_owned(),
            Scope::Table(at) => self.tables[at].name.clone(),
            Scope::Type(at) => self.types[at].ty.name.to_owned(),
        };
        let field = matches!(scope, Scope::Type(_));
        let name_of = name.name.to_owned();

        match name.space {
            Space::Table => SchemaObject::Table {
                schema,
                name: name_of,
            },
            Space::Type => SchemaObject::Type {
                schema,
                name: name_of,
            },
            Space::Column if field => SchemaObject::Attribute {
                ty: owner,
                name: name_of,
            },
            Space::Column => SchemaObject::Column {
                table: owner,
                column: name_of,
            },
            Space::Index => SchemaObject::Index {
                table: owner,
                name: name_of,
            },
            Space::Constraint => SchemaObject::Constraint {
                table: owner,
                name: name_of,
            },
            Space::Label => SchemaObject::Label {
                ty: owner,
                label: name_of,
            },
        }
    }
}
