//! What tells one named thing from another.

use crate::fold::names::{Name, Qualified, Space};
use crate::fold::spell::postgres_ident;
use crate::fold::sql::lifetime::TEMPORARY;
use crate::fold::{Mode, SchemaObject};
use crate::{DatabaseObject, Engine, ObjectKind};

/// The schema every PostgreSQL database has from the start.
pub(super) const PUBLIC: &str = "public";

/// The extension every PostgreSQL database has from the start.
const LANGUAGE: &str = "plpgsql";

/// What a statement says something is.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(in crate::fold::sql) enum Kind {
    /// One of those a schema lists.
    Object(ObjectKind),
    /// A function, procedure or aggregate, as `ROUTINE` says.
    Routine,
    /// A function of a library, which belongs to the server of MySQL. One of a
    /// schema can have the same name.
    Loadable,
    /// A temporary table.
    Table,
    /// An index of something that isn't a table of the schema.
    Index,
}

/// The kinds that share their names.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Group {
    Relation,
    Routine,
    Procedure,
    Schema,
    Trigger,
    Event,
    Extension,
    Loadable,
}

/// Whether two names are of one thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::fold::sql) enum Match {
    /// They are of two.
    Other,
    /// They may be of one, though they are written differently.
    Near,
    /// They are of one.
    Same,
}

/// The type of an argument.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) enum Argument {
    /// One of PostgreSQL's own, as `format_type` spells it.
    BuiltIn(String),
    /// One with a name, or an array of it.
    Named { ty: Qualified, array: bool },
    /// One the statement doesn't tell.
    Unknown,
}

/// What a routine of PostgreSQL takes.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Arguments {
    /// Those that are part of its name.
    pub(in crate::fold::sql) inputs: Vec<Argument>,
    /// Those with what it only gives, if it can be named by them too, as a
    /// procedure can.
    pub(in crate::fold::sql) all: Option<Vec<Argument>>,
}

/// The full name of something.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Key {
    pub(in crate::fold::sql) kind: Kind,
    /// Its name. The schema of a trigger of PostgreSQL is that of its table.
    pub(in crate::fold::sql) name: Qualified,
    /// The arguments of a routine of PostgreSQL; `None` if a statement names
    /// it without them.
    pub(in crate::fold::sql) arguments: Option<Arguments>,
    /// The table or view of a trigger, or the relation of an index.
    pub(in crate::fold::sql) on: Option<Qualified>,
}

impl Argument {
    /// Whether two arguments are of one type. When checking, a name that starts
    /// with `_` may be what PostgreSQL calls an array, and one with a schema
    /// may be the one without.
    fn compare(&self, mode: Mode, other: &Self) -> Match {
        let checks = mode == Mode::Check;
        let array = |own: &Self| {
            checks && matches!(own, Self::Named { ty, .. } if ty.name.starts_with('_'))
        };

        match (self, other) {
            (Self::Unknown, _) | (_, Self::Unknown) => Match::Near,
            (Self::BuiltIn(a), Self::BuiltIn(b)) if a == b => Match::Same,
            (Self::Named { ty, array }, Self::Named { ty: b, array: also })
                if array == also && ty == b =>
            {
                Match::Same
            }
            (Self::Named { ty, array }, Self::Named { ty: b, array: also })
                if checks && array == also && ty.ty().may_be(Engine::Postgres, b.ty()) =>
            {
                Match::Near
            }
            _ if array(self) || array(other) => Match::Near,
            _ => Match::Other,
        }
    }

    /// The argument as `format_type` spells it.
    fn spelled(&self) -> String {
        match self {
            Self::BuiltIn(spelled) => spelled.clone(),
            Self::Named { ty, array } => {
                let schema = ty.schema.as_deref().map(postgres_ident);
                let suffix = if *array { "[]" } else { "" };
                let name = postgres_ident(&ty.name);

                match schema {
                    Some(schema) => format!("{schema}.{name}{suffix}"),
                    None => name + suffix,
                }
            }
            Self::Unknown => "?".to_owned(),
        }
    }

    /// The name of its type, if it has one.
    pub(in crate::fold::sql) const fn ty_mut(&mut self) -> Option<&mut Qualified> {
        match self {
            Self::Named { ty, .. } => Some(ty),
            _ => None,
        }
    }

    /// Whether how it is spelled is known.
    pub(in crate::fold::sql) fn is_known(&self) -> bool {
        !matches!(self, Self::Unknown)
    }
}

impl Arguments {
    fn compare(&self, mode: Mode, other: &Self) -> Match {
        let inputs = compared(mode, &self.inputs, &other.inputs);
        let all = match (&self.all, &other.all) {
            (Some(a), Some(b)) => compared(mode, a, b),
            _ => Match::Other,
        };

        inputs.max(all)
    }

    /// Each of them; those of a procedure that are part of its name twice.
    pub(in crate::fold::sql) fn each(&self) -> impl Iterator<Item = &Argument> {
        self.inputs.iter().chain(self.all.iter().flatten())
    }

    pub(in crate::fold::sql) fn each_mut(&mut self) -> impl Iterator<Item = &mut Argument> {
        self.inputs.iter_mut().chain(self.all.iter_mut().flatten())
    }
}

/// Whether the lists `a` and `b` are of one routine's arguments.
fn compared(mode: Mode, a: &[Argument], b: &[Argument]) -> Match {
    if a.len() != b.len() {
        return Match::Other;
    }

    a.iter()
        .zip(b)
        .map(|(a, b)| a.compare(mode, b))
        .min()
        .unwrap_or(Match::Same)
}

impl Kind {
    fn group(self, engine: Engine) -> Group {
        match self {
            Self::Object(kind) => match kind {
                ObjectKind::Schema => Group::Schema,
                ObjectKind::Trigger => Group::Trigger,
                ObjectKind::Event => Group::Event,
                ObjectKind::Extension => Group::Extension,
                ObjectKind::Procedure if engine == Engine::MySql => Group::Procedure,
                ObjectKind::Function | ObjectKind::Procedure | ObjectKind::Aggregate => {
                    Group::Routine
                }
                ObjectKind::Sequence | ObjectKind::View | ObjectKind::MaterializedView => {
                    Group::Relation
                }
            },
            Self::Routine => Group::Routine,
            Self::Loadable => Group::Loadable,
            Self::Table | Self::Index => Group::Relation,
        }
    }

    /// Whether a statement on `self` can be on something that is `other`.
    fn fits(self, other: Self) -> bool {
        match (self, other) {
            (Self::Routine, Self::Object(kind)) => kind.is_routine(),
            (Self::Object(own), Self::Object(kind)) if own.is_routine() => own == kind,
            _ => true,
        }
    }

    /// Whether it has rows, or a name where something with rows goes.
    pub(in crate::fold::sql) fn is_relation(self) -> bool {
        self.group(Engine::Postgres) == Group::Relation
    }

    /// Whether it is a function, procedure or aggregate.
    pub(in crate::fold::sql) fn is_routine(self) -> bool {
        self.group(Engine::Postgres) == Group::Routine
    }
}

impl Key {
    /// Something called `name` that has neither arguments nor a table.
    pub(in crate::fold::sql) const fn new(kind: Kind, name: Qualified) -> Self {
        Self {
            kind,
            name,
            arguments: None,
            on: None,
        }
    }

    /// Whether it is one of `kind`.
    pub(in crate::fold::sql) fn is(&self, kind: ObjectKind) -> bool {
        self.kind == Kind::Object(kind)
    }

    /// Whether it lives no longer than a session.
    pub(in crate::fold::sql) fn is_temporary(&self) -> bool {
        self.name.schema.as_deref() == Some(TEMPORARY)
    }

    /// Whether every database has it from the start, so that no schema lists
    /// it.
    pub(in crate::fold::sql) fn is_given(&self) -> bool {
        match self.kind {
            Kind::Object(ObjectKind::Schema) => self.name.name == PUBLIC,
            Kind::Object(ObjectKind::Extension) => self.name.name == LANGUAGE,
            _ => false,
        }
    }

    /// Whether it is made with a query, a condition or a body, which can use
    /// an operator.
    pub(in crate::fold::sql) fn has_code(&self) -> bool {
        self.kind.is_routine()
            || self.is(ObjectKind::Trigger)
            || self.is(ObjectKind::View)
            || self.is(ObjectKind::MaterializedView)
    }

    /// Whether it is a routine of PostgreSQL that takes nothing, as the
    /// function of a trigger does.
    pub(in crate::fold::sql) fn takes_nothing(&self) -> bool {
        self.arguments
            .as_ref()
            .is_some_and(|own| own.inputs.is_empty())
    }

    /// Takes what a procedure is also named by, which leaves the key by what
    /// must be unique: what a procedure only gives may be the same as another
    /// takes.
    pub(in crate::fold::sql) fn take_all(&mut self) -> Option<Vec<Argument>> {
        self.arguments.as_mut().and_then(|own| own.all.take())
    }

    /// Gives back what [`Key::take_all`] took.
    pub(in crate::fold::sql) fn put_all(&mut self, all: Option<Vec<Argument>>) {
        if let Some(arguments) = &mut self.arguments {
            arguments.all = all;
        }
    }

    /// Its name as something of a space where engines compare names as they do
    /// for its kind.
    pub(in crate::fold::sql) fn spaced(&self) -> Name<'_> {
        Name {
            space: if self.kind.is_relation() {
                Space::Table
            } else {
                Space::Index
            },
            ..self.name.table()
        }
    }

    /// Whether `self` and `other` have one name, arguments and a trigger's
    /// table aside. Building a schema knows how each name is written.
    pub(in crate::fold::sql) fn alike(&self, engine: Engine, mode: Mode, other: &Self) -> Match {
        if self.kind.group(engine) != other.kind.group(engine) {
            return Match::Other;
        }

        named(engine, mode, self.spaced(), other.spaced())
    }

    /// Whether `self` and `other` name one thing.
    pub(in crate::fold::sql) fn compare(&self, engine: Engine, mode: Mode, other: &Self) -> Match {
        let owned = match (&self.on, &other.on) {
            (Some(a), Some(b)) if engine == Engine::Postgres && self.is(ObjectKind::Trigger) => {
                named(engine, mode, a.table(), b.table())
            }
            _ => Match::Same,
        };
        let taken = match (&self.arguments, &other.arguments) {
            (Some(a), Some(b)) => a.compare(mode, b),
            (None, None) => Match::Same,
            _ => Match::Near,
        };

        self.alike(engine, mode, other).min(owned).min(taken)
    }

    /// Whether the triggers `self` and `other` may be on one table.
    pub(in crate::fold::sql) fn shares_table(
        &self,
        engine: Engine,
        mode: Mode,
        other: &Self,
    ) -> bool {
        match (&self.on, &other.on) {
            (Some(a), Some(b)) => named(engine, mode, a.table(), b.table()) != Match::Other,
            _ => self.on == other.on,
        }
    }

    /// Whether a statement on `self` can mean `other`, by its kind.
    pub(in crate::fold::sql) fn fits(&self, other: &Self) -> bool {
        self.kind.fits(other.kind)
    }

    /// What a schema lists it as; `None` for what isn't listed.
    pub(in crate::fold::sql) fn listed(&self) -> Option<DatabaseObject> {
        let Kind::Object(kind) = self.kind else {
            return None;
        };

        (!self.is_temporary()).then(|| DatabaseObject {
            schema: self.name.schema.clone(),
            arguments: self
                .arguments
                .as_ref()
                .map(|own| own.inputs.iter().map(Argument::spelled).collect()),
            table: self.on.as_ref().map(|on| on.name.clone()),
            ..DatabaseObject::new(kind, self.name.name.as_str())
        })
    }

    /// What an error or a warning calls it.
    pub(in crate::fold::sql) fn object(&self) -> SchemaObject {
        let kind = match self.kind {
            Kind::Object(kind) => kind,
            Kind::Routine | Kind::Loadable => ObjectKind::Function,
            Kind::Table | Kind::Index => {
                return SchemaObject::Table {
                    schema: self.name.schema.clone(),
                    name: self.name.name.clone(),
                };
            }
        };

        SchemaObject::Object(Box::new(
            self.listed()
                .unwrap_or_else(|| DatabaseObject::new(kind, self.name.name.as_str())),
        ))
    }
}

/// Whether `a` and `b` are one name.
fn named(engine: Engine, mode: Mode, a: Name<'_>, b: Name<'_>) -> Match {
    let hidden = |name: Name<'_>| name.schema == Some(TEMPORARY);

    if a.is(engine, b) {
        Match::Same
    } else if mode == Mode::Check && hidden(a) == hidden(b) && a.may_be(engine, b) {
        Match::Near
    } else {
        Match::Other
    }
}
