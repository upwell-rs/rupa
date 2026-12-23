//! What something depends on, as far as its statement tells: what `CASCADE`
//! takes it along with.
//!
//! PostgreSQL doesn't look into a body it is given as a string, and neither
//! does this.

use super::key::{Argument, Key};
use crate::fold::names::{Name, Qualified, Space};
use crate::fold::sql::postgres;

/// What a view, routine, trigger or extension of PostgreSQL names.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) struct Links {
    /// The relations it reads.
    pub(in crate::fold::sql) reads: Vec<Qualified>,
    /// The types it takes, gives or casts to. The name of a relation is one.
    pub(in crate::fold::sql) types: Vec<Qualified>,
    /// The functions it calls, with whatever arguments.
    pub(in crate::fold::sql) calls: Vec<Qualified>,
    /// The function a trigger executes.
    pub(in crate::fold::sql) executes: Option<Qualified>,
    /// The words that can be columns of what it reads.
    pub(in crate::fold::sql) columns: Vec<String>,
    /// Whether it reads every column there is, as `*` does.
    pub(in crate::fold::sql) every: bool,
    /// Whether it groups rows: by a primary key, it depends on that.
    pub(in crate::fold::sql) grouped: bool,
    /// Whether it has queries within others, whose columns can be named like
    /// those of a table.
    pub(in crate::fold::sql) nested: bool,
    /// The names it writes that may be anything, as those in a string.
    pub(in crate::fold::sql) loose: Vec<String>,
    /// Whether it has a type that isn't known.
    pub(in crate::fold::sql) unsure: bool,
    /// The schema an extension is in.
    pub(in crate::fold::sql) home: Option<String>,
}

/// Something that is gone.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::fold::sql) enum Target {
    Relation(Qualified),
    Column {
        table: Qualified,
        column: String,
    },
    /// The primary key of a table.
    Key(Qualified),
    Type(Qualified),
    Routine {
        key: Key,
        /// Whether another has its name, so that a call may be of that.
        overloaded: bool,
    },
    /// A sequence, which a string can name.
    Sequence(Qualified),
    Schema(String),
}

/// Whether something goes along with what it may depend on.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(in crate::fold::sql) enum Depends {
    No,
    Maybe,
    Yes,
}

impl Depends {
    fn certainly(depends: bool) -> Self {
        if depends { Self::Yes } else { Self::No }
    }

    fn possibly(depends: bool) -> Self {
        if depends { Self::Maybe } else { Self::No }
    }
}

impl Target {
    /// The name of what is gone, as an expression may write it.
    pub(in crate::fold::sql) fn name(&self) -> &str {
        match self {
            Self::Relation(name) | Self::Key(name) | Self::Type(name) | Self::Sequence(name) => {
                &name.name
            }
            Self::Column { column, .. } => column,
            Self::Routine { key, .. } => &key.name.name,
            Self::Schema(name) => name,
        }
    }
}

impl Links {
    /// Nothing.
    pub(in crate::fold::sql) const fn new() -> Self {
        Self {
            reads: Vec::new(),
            types: Vec::new(),
            calls: Vec::new(),
            executes: None,
            columns: Vec::new(),
            every: false,
            grouped: false,
            nested: false,
            loose: Vec::new(),
            unsure: false,
            home: None,
        }
    }

    /// Gives each name the form `written` has for it.
    pub(in crate::fold::sql) fn canonical(&mut self, written: impl Fn(Name<'_>) -> Qualified) {
        let spaces = [
            (&mut self.reads, Space::Table),
            (&mut self.types, Space::Type),
            (&mut self.calls, Space::Index),
        ];

        for (names, space) in spaces {
            for name in names {
                *name = written(Name {
                    space,
                    ..name.table()
                });
            }
        }

        if let Some(function) = &mut self.executes {
            *function = written(function.table());
        }
    }

    /// Whether what is called `key` and has these links goes with `target`.
    /// `known` are the names `target` has and had, and `others` tells whether
    /// a relation other than the table of a column may have one of its name.
    pub(in crate::fold::sql) fn depends(
        &self,
        key: &Key,
        target: &Target,
        known: &[&str],
        others: impl Fn(&Qualified) -> bool,
    ) -> Depends {
        let loose = |names: &[&str]| {
            Depends::possibly(
                self.loose
                    .iter()
                    .any(|own| names.iter().any(|name| own.eq_ignore_ascii_case(name))),
            )
        };
        let on = |name: &Qualified| key.on.as_ref() == Some(name);

        match target {
            Target::Relation(name) | Target::Sequence(name) => {
                Depends::certainly(on(name) || self.reads.contains(name) || self.takes(key, name))
                    .max(loose(known))
                    .max(Depends::possibly(self.unsure))
            }
            Target::Type(name) => Depends::certainly(self.takes(key, name))
                .max(loose(known))
                .max(Depends::possibly(self.unsure)),
            Target::Key(table) => Depends::possibly(self.grouped && self.reads.contains(table)),
            Target::Column { table, column } => {
                let named = self.columns.contains(column);
                let lone =
                    !self.nested && !self.reads.iter().any(|own| own != table && others(own));

                if on(table) || lone {
                    Depends::certainly(named && (on(table) || self.reads.contains(table)))
                } else {
                    Depends::possibly(named && self.reads.contains(table))
                }
            }
            Target::Routine { key, overloaded } => {
                let calls = self.calls.contains(&key.name);
                let own = key.name.schema.is_none() && postgres::is_known_call(&key.name.name);

                if calls && (*overloaded || own) {
                    return Depends::Maybe;
                }

                Depends::certainly(calls || self.executes.as_ref() == Some(&key.name))
                    .max(loose(known))
            }
            Target::Schema(name) => {
                let inside = |own: &Qualified| own.schema.as_ref() == Some(name);
                let mut named = self
                    .reads
                    .iter()
                    .chain(&self.types)
                    .chain(&self.calls)
                    .chain(&self.executes)
                    .chain(&key.on)
                    .chain([&key.name])
                    .chain(taken(key));

                Depends::certainly(named.any(inside) || self.home.as_ref() == Some(name))
                    .max(loose(known))
            }
        }
    }

    /// Whether what is called `key` and has these links may go with something
    /// that is or was called one of `known`, however it is written: the search
    /// path isn't known.
    pub(in crate::fold::sql) fn may_depend(&self, key: &Key, known: &[&str]) -> bool {
        let is_known = |own: &str| known.iter().any(|name| own.eq_ignore_ascii_case(name));

        self.unsure
            || self.every
            || self
                .reads
                .iter()
                .chain(&self.types)
                .chain(&self.calls)
                .chain(&self.executes)
                .chain(&key.on)
                .chain(taken(key))
                .any(|own| is_known(&own.name) || own.schema.as_deref().is_some_and(is_known))
            || self
                .columns
                .iter()
                .chain(&self.loose)
                .any(|own| is_known(own))
    }

    /// Whether the type `name` is one of its own or of its arguments.
    fn takes(&self, key: &Key, name: &Qualified) -> bool {
        self.types.contains(name) || taken(key).any(|own| own == name)
    }

    /// Whether it uses the type `name`, which it certainly names.
    pub(in crate::fold::sql) fn uses_type(&self, key: &Key, name: Name<'_>) -> bool {
        taken(key)
            .chain(&self.types)
            .any(|own| own.schema.as_deref() == name.schema && own.name == name.name)
    }

    /// Every name it has with a schema or without.
    pub(in crate::fold::sql) fn each_mut(&mut self) -> impl Iterator<Item = &mut Qualified> {
        self.reads
            .iter_mut()
            .chain(&mut self.types)
            .chain(&mut self.calls)
            .chain(&mut self.executes)
    }

    /// Every name of `space` it has, to change.
    pub(in crate::fold::sql) fn names_mut(
        &mut self,
        space: Space,
    ) -> impl Iterator<Item = &mut Qualified> {
        let relations = self.reads.iter_mut().filter(move |_| space == Space::Table);
        let types = self
            .types
            .iter_mut()
            .filter(move |_| matches!(space, Space::Table | Space::Type));
        let routines = self
            .calls
            .iter_mut()
            .chain(&mut self.executes)
            .filter(move |_| space == Space::Index);

        relations.chain(types).chain(routines)
    }
}

/// The types with a name among the arguments of `key`.
fn taken(key: &Key) -> impl Iterator<Item = &Qualified> {
    key.arguments
        .iter()
        .flat_map(|own| own.each())
        .filter_map(|own| match own {
            Argument::Named { ty, .. } => Some(ty),
            _ => None,
        })
}
