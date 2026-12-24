//! What a statement does to something with a name that is neither a table nor
//! a type.

use super::super::names::Qualified;
use super::super::types::Drops;
use super::change::{Called, Change, DataType, Drop, NewName};
use super::cursor::Cursor;
use super::lifetime::Lifetime;
use super::objects::{Kind, Links};
use super::schedule::Schedule;
use crate::ObjectKind;

/// Something as a statement names it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct Named {
    pub(super) kind: Kind,
    pub(super) name: Qualified,
    /// What a routine of PostgreSQL takes; `None` if it is named without.
    pub(super) parameters: Option<Vec<Parameter>>,
    /// The table or view of a trigger.
    pub(super) on: Option<Qualified>,
}

/// A parameter of a routine.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct Parameter {
    pub(super) way: Way,
    pub(super) ty: ParameterType,
}

/// Which way the value of a parameter goes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold) enum Way {
    /// In, or in and out.
    In,
    /// Only out, so that it isn't part of the name of a function.
    Out,
}

/// The type of a parameter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum ParameterType {
    Type(DataType),
    /// That of a column, as `%TYPE` says.
    Column {
        table: Qualified,
        column: String,
    },
    /// One that can't be read.
    Unknown,
}

/// What a statement does if there is such a thing already.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold) enum Existing {
    /// It fails.
    Refuse,
    /// It keeps that and does nothing, as `IF NOT EXISTS` says.
    Keep,
    /// It replaces that, as `OR REPLACE` says.
    Replace,
}

/// What a statement does if nothing has the name it gives.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold) enum Missing {
    /// It fails.
    Refuse,
    /// It does nothing, as `IF EXISTS` says.
    Pass,
}

/// Something to create.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct NewObject {
    pub(super) named: Named,
    pub(super) existing: Existing,
    /// What it depends on, but for the types it takes and gives.
    pub(super) links: Links,
    /// The types it gives.
    pub(super) gives: Vec<ParameterType>,
    /// What the query that fills it calls.
    pub(super) called: Called,
    /// When an event runs.
    pub(super) schedule: Schedule,
    /// The column a sequence belongs to.
    pub(super) owner: Option<Owner>,
}

/// The column a sequence belongs to.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct Owner {
    pub(super) table: Qualified,
    pub(super) column: String,
}

/// Things to drop.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct DropObjects {
    pub(super) objects: Vec<Named>,
    pub(super) if_exists: Missing,
    pub(super) drops: Drops,
}

/// Something to give another name or schema.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct RenameObject {
    pub(super) object: Named,
    pub(super) to: NewName,
    pub(super) if_exists: Missing,
}

/// Something to change in a way that a schema doesn't list.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) struct AlterObject {
    pub(super) object: Named,
    pub(super) if_exists: Missing,
    pub(super) effect: Effect,
}

/// What a change of something means for what is known of it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold) enum Effect {
    /// Nothing.
    None,
    /// It may go along with something from now on.
    Uncertain,
    /// It may have brought or taken what no statement names, and is in this
    /// schema now if there is one.
    Extended(Option<String>),
    /// The event runs by other clauses, and gets a new name if there is one.
    Scheduled(Schedule, Option<NewName>),
    /// The sequence belongs to this column now, or to none.
    Owned(Option<Owner>),
}

impl Named {
    /// Something of `kind` called `name`.
    pub(super) const fn new(kind: ObjectKind, name: Qualified) -> Self {
        Self::of(Kind::Object(kind), name)
    }

    pub(super) const fn of(kind: Kind, name: Qualified) -> Self {
        Self {
            kind,
            name,
            parameters: None,
            on: None,
        }
    }

    /// The trigger `name` on `table`.
    pub(super) fn trigger(name: Qualified, table: Qualified) -> Self {
        Self {
            on: Some(table),
            ..Self::new(ObjectKind::Trigger, name)
        }
    }
}

impl NewObject {
    /// Creates `named`, which runs no query and names nothing else.
    pub(super) fn new(named: Named, existing: Existing) -> Self {
        Self {
            named,
            existing,
            links: Links::new(),
            gives: Vec::new(),
            called: Called::nothing(),
            schedule: Schedule::default(),
            owner: None,
        }
    }

    /// Creates the temporary table `name`.
    pub(super) fn temporary(name: Qualified) -> Self {
        let name = Lifetime::Temporary.placed(name);

        Self::new(Named::of(Kind::Table, name), Existing::Keep)
    }
}

impl From<NewObject> for Change {
    fn from(new: NewObject) -> Self {
        Self::CreateObject(Box::new(new))
    }
}

impl Existing {
    /// Passes `IF NOT EXISTS` at `cursor`, which says [`Existing::Keep`]
    /// unless `self` says something already.
    pub(super) fn or_kept(self, cursor: &mut Cursor<'_>) -> Self {
        let kept = cursor.eat(&["IF", "NOT", "EXISTS"]);

        match self {
            Self::Refuse if kept => Self::Keep,
            own => own,
        }
    }
}

impl Missing {
    /// What a statement with or without `IF EXISTS` does.
    pub(super) const fn of(if_exists: bool) -> Self {
        if if_exists { Self::Pass } else { Self::Refuse }
    }
}

impl DropObjects {
    /// What `dropped` drops, each of its names being what `named` makes of it.
    pub(super) fn of(dropped: Drop, named: impl Fn(Qualified) -> Named) -> Self {
        Self {
            objects: dropped.names.into_iter().map(named).collect(),
            if_exists: Missing::of(dropped.if_exists),
            drops: dropped.drops,
        }
    }
}

impl Cursor<'_> {
    /// Passes `OR REPLACE` if it comes next.
    pub(super) fn or_replace(&mut self) -> Existing {
        if self.eat(&["OR", "REPLACE"]) {
            Existing::Replace
        } else {
            Existing::Refuse
        }
    }

    /// Passes `IF EXISTS` if it comes next.
    pub(super) fn if_exists(&mut self) -> Missing {
        Missing::of(self.eat(&["IF", "EXISTS"]))
    }
}
