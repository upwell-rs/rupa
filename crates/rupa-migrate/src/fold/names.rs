//! How each engine compares names, and the names it gives the keys a
//! migration leaves unnamed.

use rupa_core::ir::TableRef;
use rupa_core::schema::TypeRef;

use super::sqlite::MAIN;
use crate::Engine;

/// The schema PostgreSQL creates unqualified names in unless told otherwise.
const PUBLIC: &str = "public";

/// The longest PostgreSQL name, in bytes.
const POSTGRES_NAME_BYTES: usize = 63;

/// What a name names, since engines compare some names without case.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Space {
    /// Tables.
    Table,
    /// Enum and composite types.
    Type,
    /// Columns, and the fields of a composite type.
    Column,
    /// Indexes, and on MySQL unique constraints, which are indexes there.
    Index,
    /// Constraints.
    Constraint,
    /// The labels of an enum.
    Label,
}

/// A name as a step writes it, or as the schema so far has it.
#[derive(Debug, Clone, Copy)]
pub(super) struct Name<'n> {
    pub(super) space: Space,
    /// The schema a table, type or index is named with; `None` for what
    /// belongs to a table or type.
    pub(super) schema: Option<&'n str>,
    pub(super) name: &'n str,
}

impl<'n> Name<'n> {
    /// The name as a connection of `engine` finds it by default, without
    /// PostgreSQL's `public` or SQLite's `main`.
    pub(super) fn at_home(self, engine: Engine) -> Self {
        let home = match engine {
            Engine::Postgres => self.schema == Some(PUBLIC),
            Engine::MySql => false,
            Engine::Sqlite => self
                .schema
                .is_some_and(|schema| schema.eq_ignore_ascii_case(MAIN)),
        };

        Self {
            schema: self.schema.filter(|_| !home),
            ..self
        }
    }

    /// A name of something within a table or type.
    pub(super) const fn member(space: Space, name: &'n str) -> Self {
        Self {
            space,
            schema: None,
            name,
        }
    }

    /// The name of a table.
    pub(super) const fn table(schema: Option<&'n str>, name: &'n str) -> Self {
        Self {
            space: Space::Table,
            schema,
            name,
        }
    }

    /// Whether both certainly name one thing on `engine`.
    pub(super) fn is(self, engine: Engine, other: Name<'_>) -> bool {
        self.space == other.space
            && self.schema == other.schema
            && same(engine, self.space, self.name, other.name)
    }

    /// Whether the two may name one thing on `engine`, though they are
    /// written differently: with and without a schema, since the search path
    /// or selected database isn't known, or on MySQL in another case, which
    /// the server's settings tell apart or don't.
    pub(super) fn may_be(self, engine: Engine, other: Name<'_>) -> bool {
        let near = |a: &str, b: &str| {
            if engine == Engine::Postgres || self.space == Space::Type {
                a == b
            } else {
                a.eq_ignore_ascii_case(b)
            }
        };
        let schemas = match (self.schema, other.schema) {
            (Some(a), Some(b)) => near(a, b),
            _ => true,
        };

        self.space == other.space
            && schemas
            && near(self.name, other.name)
            && !self.is(engine, other)
    }
}

impl From<TableRef> for Name<'static> {
    fn from(table: TableRef) -> Self {
        Self {
            space: Space::Table,
            schema: table.schema,
            name: table.name,
        }
    }
}

impl From<TypeRef> for Name<'static> {
    fn from(ty: TypeRef) -> Self {
        Self {
            space: Space::Type,
            schema: ty.schema,
            name: ty.name,
        }
    }
}

/// The name of a table or type, kept beyond the step that gives it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct Qualified {
    pub(super) schema: Option<String>,
    pub(super) name: String,
}

impl Qualified {
    /// The name of a table.
    pub(super) fn table(&self) -> Name<'_> {
        self.of(Space::Table)
    }

    /// The name of a type.
    pub(super) fn ty(&self) -> Name<'_> {
        self.of(Space::Type)
    }

    fn of(&self, space: Space) -> Name<'_> {
        Name {
            space,
            schema: self.schema.as_deref(),
            name: &self.name,
        }
    }
}

impl From<Name<'_>> for Qualified {
    fn from(name: Name<'_>) -> Self {
        Self {
            schema: name.schema.map(str::to_owned),
            name: name.name.to_owned(),
        }
    }
}

/// Whether `a` and `b` are one name of `space` on `engine`. PostgreSQL
/// compares quoted names exactly; MySQL compares columns, indexes and
/// constraints without case, and SQLite every name but a label. A type has a
/// name of its own on PostgreSQL only, so it is compared exactly everywhere.
pub(super) fn same(engine: Engine, space: Space, a: &str, b: &str) -> bool {
    let caseless = match engine {
        Engine::Postgres => false,
        Engine::MySql => matches!(space, Space::Column | Space::Index | Space::Constraint),
        Engine::Sqlite => !matches!(space, Space::Label | Space::Type),
    };

    if caseless {
        a.eq_ignore_ascii_case(b)
    } else {
        a == b
    }
}

/// PostgreSQL's name for an unnamed key: `name1_name2_label`, or
/// `name1_label` without a `name2`, the longer part shortened first to fit 63
/// bytes, and the label numbered from 1 while `taken` says the name is in use.
pub(super) fn postgres(
    name1: &str,
    name2: Option<&str>,
    label: &str,
    taken: impl Fn(&str) -> bool,
) -> String {
    let mut name = object_name(name1, name2, label);
    let mut pass = 0;

    while taken(&name) {
        pass += 1;
        name = object_name(name1, name2, &format!("{label}{pass}"));
    }

    name
}

/// `name1_name2_label`, cut as PostgreSQL's `makeObjectName` cuts it.
fn object_name(name1: &str, name2: Option<&str>, label: &str) -> String {
    let separators = 1 + usize::from(name2.is_some());
    let available = POSTGRES_NAME_BYTES.saturating_sub(label.len() + separators);
    let (mut first, mut second) = (name1.len(), name2.map_or(0, str::len));

    while first + second > available {
        if first > second {
            first -= 1;
        } else {
            second -= 1;
        }
    }

    match name2 {
        Some(name2) => format!("{}_{}_{label}", clip(name1, first), clip(name2, second)),
        None => format!("{}_{label}", clip(name1, first)),
    }
}

/// `name` as PostgreSQL keeps it, which cuts one that is too long.
pub(super) fn postgres_cut(name: &str) -> &str {
    clip(name, POSTGRES_NAME_BYTES.min(name.len()))
}

/// The longest start of `name` of at most `bytes` bytes.
fn clip(name: &str, bytes: usize) -> &str {
    let mut end = bytes;

    while !name.is_char_boundary(end) {
        end -= 1;
    }

    &name[..end]
}

/// MySQL's name for an index named after `base`: `base`, else `base_2`,
/// `base_3` and on while `taken` says the name is in use.
pub(super) fn mysql_index(base: &str, taken: impl Fn(&str) -> bool) -> String {
    let mut name = base.to_owned();
    let mut number = 1;

    while taken(&name) {
        number += 1;
        name = format!("{base}_{number}");
    }

    name
}
