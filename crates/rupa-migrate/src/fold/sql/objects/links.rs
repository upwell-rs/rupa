//! What something depends on, as far as its statement tells: what `CASCADE`
//! takes it along with.
//!
//! PostgreSQL doesn't look into a body it is given as a string, and neither
//! does this.

use super::key::{Argument, Key, PUBLIC};
use super::queries::{Column, Origin, Query, Scope};
use crate::ObjectKind;
use crate::fold::names::{Name, Qualified, Space};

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
    /// The columns it reads of the tables that were known when it was made.
    pub(in crate::fold::sql) columns: Vec<Column>,
    /// Its queries, until that is worked out.
    pub(in crate::fold::sql) queries: Vec<Query>,
    /// Every word in it that can be a column, once its queries are worked out.
    pub(in crate::fold::sql) words: Vec<String>,
    /// Those that are fields of a value.
    pub(in crate::fold::sql) fields: Vec<String>,
    /// Whether it may read a column without its name, as `*`, `NATURAL` or an
    /// alias with columns do.
    pub(in crate::fold::sql) every: bool,
    /// Whether it groups rows: by a primary key, it depends on that.
    pub(in crate::fold::sql) grouped: bool,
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
        /// Whether a call by its name may be of another.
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
            queries: Vec::new(),
            words: Vec::new(),
            fields: Vec::new(),
            every: false,
            grouped: false,
            loose: Vec::new(),
            unsure: false,
            home: None,
        }
    }

    /// Adds what `other` names, whose queries can also name the columns that
    /// `outer` tells.
    pub(in crate::fold::sql) fn extend(&mut self, other: Self, outer: Option<Scope>) {
        let before = self.queries.len();

        self.queries.extend(
            other
                .queries
                .into_iter()
                .map(|own| own.moved(before, outer)),
        );
        self.reads.extend(other.reads);
        self.types.extend(other.types);
        self.calls.extend(other.calls);
        self.words.extend(other.words);
        self.fields.extend(other.fields);
        self.loose.extend(other.loose);
        self.every |= other.every;
        self.grouped |= other.grouped;
        self.unsure |= other.unsure;
    }

    /// Gives each name the form `written` has for it.
    pub(in crate::fold::sql) fn canonical(&mut self, written: impl Fn(Name<'_>) -> Qualified) {
        let sources = self.queries.iter_mut().flat_map(|query| {
            let named = query.named.iter_mut().filter_map(|own| own.of.as_mut());
            let relations = query
                .sources
                .iter_mut()
                .filter_map(|own| match &mut own.origin {
                    Origin::Relation(name) => Some(name),
                    _ => None,
                });

            named.chain(relations)
        });

        for name in sources {
            *name = written(name.table());
        }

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
    /// `known` are the names `target` has and had.
    pub(in crate::fold::sql) fn depends(
        &self,
        key: &Key,
        target: &Target,
        known: &[&str],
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
            Target::Column { table, column } => self
                .columns
                .iter()
                .filter(|own| own.table == *table && own.name == *column)
                .map(|own| own.depends)
                .max()
                .unwrap_or(Depends::No),
            Target::Routine { key, overloaded } => {
                let calls = self.calls.contains(&key.name);

                if calls && *overloaded {
                    return Depends::Maybe;
                }

                Depends::certainly(calls || self.runs(key)).max(loose(known))
            }
            Target::Schema(name) => {
                let inside = |own: &Qualified| own.schema.as_ref() == Some(name);
                let mut named = self.each(key).chain([&key.name]);
                let homeless =
                    key.is(ObjectKind::Extension) && self.home.is_none() && name == PUBLIC;

                Depends::certainly(named.any(inside) || self.home.as_ref() == Some(name))
                    .max(loose(known))
                    .max(Depends::possibly(homeless))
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
                .each(key)
                .any(|own| is_known(&own.name) || own.schema.as_deref().is_some_and(is_known))
            || self
                .words
                .iter()
                .chain(&self.loose)
                .any(|own| is_known(own))
    }

    /// Whether it is of a trigger that executes the function `key`, which is
    /// one that takes nothing.
    pub(in crate::fold::sql) fn runs(&self, key: &Key) -> bool {
        key.takes_nothing() && self.executes.as_ref() == Some(&key.name)
    }

    /// Follows the routine `old` to the name `new`. If calls by its name may be
    /// of another, each may be of either from now on.
    pub(in crate::fold::sql) fn renamed_routine(&mut self, old: &Key, new: &Key, overloaded: bool) {
        if self.runs(old) {
            self.executes = Some(new.name.clone());
        }

        if overloaded {
            let calls = self.calls.extract_if(.., |own| *own == old.name);

            self.loose.extend(calls.map(|own| own.name));
        } else {
            for own in self.calls.iter_mut().filter(|own| **own == old.name) {
                own.clone_from(&new.name);
            }
        }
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

    /// Every name that what is called `key` and has these links names with a
    /// schema or without, its own aside.
    fn each<'a>(&'a self, key: &'a Key) -> impl Iterator<Item = &'a Qualified> {
        self.reads
            .iter()
            .chain(&self.types)
            .chain(&self.calls)
            .chain(&self.executes)
            .chain(&key.on)
            .chain(taken(key))
    }

    /// Every name it has with a schema or without.
    pub(in crate::fold::sql) fn each_mut(&mut self) -> impl Iterator<Item = &mut Qualified> {
        self.reads
            .iter_mut()
            .chain(&mut self.types)
            .chain(&mut self.calls)
            .chain(&mut self.executes)
            .chain(self.columns.iter_mut().map(|own| &mut own.table))
    }

    /// Every name of a relation or type it has that `space` holds, to change.
    pub(in crate::fold::sql) fn names_mut(
        &mut self,
        space: Space,
    ) -> impl Iterator<Item = &mut Qualified> {
        let relations = self
            .reads
            .iter_mut()
            .chain(self.columns.iter_mut().map(|own| &mut own.table))
            .filter(move |_| space == Space::Table);
        let types = self
            .types
            .iter_mut()
            .filter(move |_| matches!(space, Space::Table | Space::Type));

        relations.chain(types)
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
