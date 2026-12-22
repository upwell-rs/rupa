//! The schema so far: what earlier steps created and who created it, what
//! they dropped or renamed, and how certain each of those is.

use rupa_core::ir::TableRef;
use rupa_core::schema::{ConstraintKind, TypeRef};

use super::names::{self, Space};
use super::{FoldErrorKind, SchemaObject};
use crate::{DatabaseColumn, DatabaseForeignKey, DatabaseIndex, Engine};

/// The schema the steps folded so far leave behind, in which the next step
/// is checked. `M` names the migration of a step.
///
/// A step whose changes can't be read makes everything known so far
/// uncertain: it starts a new epoch. What an earlier epoch knows is never an
/// error, and a name no step created is only reported in the first epoch.
#[derive(Debug)]
pub(crate) struct Context<M> {
    pub(super) engine: Engine,
    pub(super) mode: Mode,
    pub(super) epoch: u32,
    pub(super) tables: Vec<TableState<M>>,
    pub(super) types: Vec<TypeState<M>>,
    pub(super) gone: Vec<Gone<M>>,
    /// The names the steps used that no earlier step created, since the
    /// caller last took them.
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
#[derive(Debug)]
pub(super) struct Made<M> {
    pub(super) by: M,
    pub(super) since: u32,
}

/// Something with a name and who made it: a label, or a key's name.
#[derive(Debug)]
pub(super) struct Named<M> {
    pub(super) made: Made<M>,
    pub(super) name: String,
}

/// A table.
#[derive(Debug)]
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
}

/// A column of a table, or a field of a composite type.
#[derive(Debug)]
pub(super) struct ColumnState<M> {
    pub(super) made: Made<M>,
    pub(super) column: DatabaseColumn,
    pub(super) uses: Option<TypeUse>,
}

/// A type a column or field is of, or holds an array of.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct TypeUse {
    pub(super) schema: Option<String>,
    pub(super) name: String,
    pub(super) array: bool,
}

/// A `CHECK` or `UNIQUE` constraint. A check's columns aren't known.
#[derive(Debug)]
pub(super) struct ConstraintState<M> {
    pub(super) named: Named<M>,
    pub(super) kind: ConstraintKind,
    pub(super) columns: Vec<String>,
}

/// An index, and whether MySQL made it for a foreign key, which it drops
/// once another index serves the key.
#[derive(Debug)]
pub(super) struct IndexState<M> {
    pub(super) made: Made<M>,
    pub(super) index: DatabaseIndex,
    pub(super) implicit: bool,
}

/// An enum or a composite type.
#[derive(Debug)]
pub(super) struct TypeState<M> {
    pub(super) made: Made<M>,
    pub(super) schema: Option<String>,
    pub(super) name: String,
    pub(super) body: TypeBody<M>,
}

/// What a type is made of.
#[derive(Debug)]
pub(super) enum TypeBody<M> {
    /// An enum's labels, in order.
    Enum(Vec<Named<M>>),
    /// A composite's fields, in order.
    Composite(Vec<ColumnState<M>>),
}

/// Something a step dropped or renamed, and the migration that did.
#[derive(Debug)]
pub(super) struct Gone<M> {
    pub(super) object: SchemaObject,
    pub(super) by: M,
    pub(super) since: u32,
    pub(super) renamed: Option<String>,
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
            gone: Vec::new(),
            unknown: Vec::new(),
        }
    }

    /// Something a step can't read changed whatever it may have: from here
    /// on nothing known so far is certain.
    pub(crate) fn uncertain(&mut self) {
        self.epoch += 1;
    }

    /// A step rupa can't read: refused when building a schema, and making
    /// everything uncertain when checking.
    pub(super) fn unreadable(&mut self) -> Result<(), FoldErrorKind<M>> {
        if self.mode == Mode::Fold {
            return Err(FoldErrorKind::Unreadable);
        }

        self.uncertain();

        Ok(())
    }

    /// `by`'s mark on what it makes now.
    pub(super) fn made(&self, by: &M) -> Made<M> {
        Made {
            by: by.clone(),
            since: self.epoch,
        }
    }

    /// Whether `a` and `b` are one name of `space`.
    pub(super) fn same(&self, space: Space, a: &str, b: &str) -> bool {
        names::same(self.engine, space, a, b)
    }

    /// The table `table` names.
    pub(super) fn find_table(&self, table: TableRef) -> Option<usize> {
        self.tables.iter().position(|state| {
            state.schema.as_deref() == table.schema
                && self.same(Space::Table, &state.name, table.name)
        })
    }

    /// The type `ty` names.
    pub(super) fn find_type(&self, ty: TypeRef) -> Option<usize> {
        self.types.iter().position(|state| {
            state.schema.as_deref() == ty.schema && self.same(Space::Type, &state.name, ty.name)
        })
    }

    /// The live table `table` names, refusing one a certain step dropped or
    /// renamed; `None` for one no step made, noted as unknown.
    pub(super) fn table(&mut self, table: TableRef) -> Result<Option<usize>, FoldErrorKind<M>> {
        let found = self.find_table(table);

        self.resolve(found, || table_object(table))
    }

    /// The live type `ty` names, as [`table`](Self::table) finds a table.
    pub(super) fn ty(&mut self, ty: TypeRef) -> Result<Option<usize>, FoldErrorKind<M>> {
        let found = self.find_type(ty);

        self.resolve(found, || type_object(ty))
    }

    /// The position of column `name` of table `at`, as
    /// [`table`](Self::table) finds a table.
    pub(super) fn column(
        &mut self,
        at: usize,
        name: &str,
    ) -> Result<Option<usize>, FoldErrorKind<M>> {
        let table = &self.tables[at];
        let found = table
            .columns
            .iter()
            .position(|state| self.same(Space::Column, &state.column.name, name));
        let object = SchemaObject::Column {
            table: table.name.clone(),
            column: name.to_owned(),
        };

        self.resolve(found, || object)
    }

    /// `found`, or else why a step can't use `object`: a certain step dropped
    /// or renamed it, or, when building a schema, no step made it. One that
    /// an uncertain step may have made again is `None`, and so is one no step
    /// made when checking, which is noted as unknown in the first epoch.
    pub(super) fn resolve<T>(
        &mut self,
        found: Option<T>,
        object: impl FnOnce() -> SchemaObject,
    ) -> Result<Option<T>, FoldErrorKind<M>> {
        if found.is_some() {
            return Ok(found);
        }

        let object = object();
        let gone = self
            .gone
            .iter()
            .rev()
            .find(|gone| names::same_object(self.engine, &gone.object, &object));

        match gone {
            Some(gone) if gone.since == self.epoch => Err(match &gone.renamed {
                Some(to) => FoldErrorKind::Renamed {
                    object,
                    to: to.clone(),
                    by: gone.by.clone(),
                },
                None => FoldErrorKind::Dropped {
                    object,
                    by: gone.by.clone(),
                },
            }),
            Some(_) => Ok(None),
            None if self.mode == Mode::Fold => Err(FoldErrorKind::Unknown { object }),
            None => {
                if self.epoch == 0 {
                    self.unknown.push(object);
                }

                Ok(None)
            }
        }
    }

    /// Refuses to make `object` again while a certain step's `existing` one
    /// lives.
    pub(super) fn fresh(
        &self,
        existing: Option<&Made<M>>,
        object: impl FnOnce() -> SchemaObject,
    ) -> Result<(), FoldErrorKind<M>> {
        match existing {
            Some(made) if made.since == self.epoch => Err(FoldErrorKind::Exists {
                object: object(),
                by: made.by.clone(),
            }),
            _ => Ok(()),
        }
    }

    /// Records that `by` dropped `object`, or renamed it to `renamed`.
    pub(super) fn bury(&mut self, object: SchemaObject, by: &M, renamed: Option<&str>) {
        self.unbury(&object);
        self.gone.push(Gone {
            object,
            by: by.clone(),
            since: self.epoch,
            renamed: renamed.map(str::to_owned),
        });
    }

    /// Forgets that `object` was dropped or renamed, since it exists again.
    pub(super) fn unbury(&mut self, object: &SchemaObject) {
        let engine = self.engine;

        self.gone
            .retain(|gone| !names::same_object(engine, &gone.object, object));
    }
}

/// The object `table` names.
pub(super) fn table_object(table: TableRef) -> SchemaObject {
    SchemaObject::Table {
        schema: table.schema.map(str::to_owned),
        name: table.name.to_owned(),
    }
}

/// The object `ty` names.
pub(super) fn type_object(ty: TypeRef) -> SchemaObject {
    SchemaObject::Type {
        schema: ty.schema.map(str::to_owned),
        name: ty.name.to_owned(),
    }
}
