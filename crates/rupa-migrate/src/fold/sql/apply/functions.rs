//! The functions that go along with something dropped: `CASCADE` takes those
//! that name it, and then whatever calls them.

use crate::fold::sql::change::Called;
use crate::fold::sql::mentions::{Strings, calls, mentions};
use crate::fold::sql::postgres;
use crate::fold::{Context, FoldErrorKind, Mode};

impl<M: Clone> Context<M> {
    /// `names` and those they had before.
    pub(super) fn with_former<'a>(&'a self, names: &'a [String]) -> Vec<&'a str> {
        closed(names.iter().map(String::as_str).collect(), |name| {
            self.former_names(name).collect()
        })
    }

    fn former_names(&self, name: &str) -> impl Iterator<Item = &str> {
        self.reader
            .former
            .iter()
            .filter(move |own| own.now == name)
            .map(|own| own.name.as_str())
    }

    /// The functions that may go with `names`. One that takes its type from a
    /// column doesn't say which that is, and one on a view may go with what
    /// the view reads.
    pub(super) fn functions_of(&self, names: &[String]) -> Vec<String> {
        let functions = &self.reader.functions;
        let views: Vec<&str> = self.reader.asides.names().map(|own| own.name).collect();
        let unsure = functions
            .iter()
            .filter(|own| own.copied || own.names.iter().any(|name| views.contains(&name.as_str())))
            .map(|own| own.name.as_str());
        let gone = names.iter().map(String::as_str).chain(unsure).collect();
        let gone = closed(gone, |name| {
            let along = functions
                .iter()
                .filter(|own| own.names.iter().any(|other| other == name))
                .map(|own| own.name.as_str());

            self.former_names(name).chain(along).collect()
        });

        functions
            .iter()
            .filter(|own| gone.contains(&own.name.as_str()))
            .map(|own| own.name.clone())
            .collect()
    }

    /// The tables or views `relations` are gone with `CASCADE`, and
    /// `sequences` with them, or types that no step made. What is of the type
    /// of one went along too.
    pub(super) fn reached_from(
        &mut self,
        relations: &[String],
        mut sequences: Vec<String>,
    ) -> Result<(), FoldErrorKind<M>> {
        let known = self.with_former(relations);
        let typed = self
            .every_column()
            .filter_map(|column| column.uses.as_ref())
            .any(|used| known.contains(&used.ty.name.as_str()));
        let named = self.expressions().any(|text| {
            known
                .iter()
                .any(|name| mentions(text, name, Strings::Relations))
        });

        if typed || named {
            return self.unreadable();
        }

        sequences.extend(self.functions_of(relations));

        self.reached(&sequences)
    }

    /// Whether a query may change the schema through what it calls. One of
    /// PostgreSQL's own functions may be another that SQL made, if that has
    /// the same name.
    pub(super) fn may_change(&self, called: &Called) -> bool {
        match called {
            Called::BuiltIn(names) => names
                .iter()
                .any(|name| self.reader.functions.iter().any(|own| own.name == *name)),
            Called::Unknown => true,
        }
    }

    /// Whether an expression calls a function that is only known by its name,
    /// when checking: another than the migrations may have made it.
    pub(super) fn calls_unknown(&self) -> bool {
        let known = |name: &str| {
            postgres::is_known_call(name)
                || self.reader.functions.iter().any(|own| own.name == name)
        };

        self.mode == Mode::Check && self.expressions().flat_map(calls).any(|name| !known(&name))
    }
}

/// `names` and all that `more` gives for each of them, each once.
fn closed<'a>(names: Vec<&'a str>, more: impl Fn(&str) -> Vec<&'a str>) -> Vec<&'a str> {
    let mut all = names;
    let mut at = 0;

    while at < all.len() {
        for name in more(all[at]) {
            if !all.contains(&name) {
                all.push(name);
            }
        }

        at += 1;
    }

    all
}
