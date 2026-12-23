//! What goes along with something dropped: `CASCADE` takes what names it, and
//! then whatever names that.

use crate::fold::sql::change::Called;
use crate::fold::sql::mentions::{calls, mentions};
use crate::fold::sql::objects::{Depends, Key, Kind, Target};
use crate::fold::sql::postgres;
use crate::fold::{Context, FoldErrorKind, Mode};

impl<M: Clone> Context<M> {
    /// `names` and those they had before.
    pub(super) fn with_former<'a>(
        &'a self,
        names: impl IntoIterator<Item = &'a str>,
    ) -> Vec<&'a str> {
        let mut all: Vec<_> = names.into_iter().collect();
        let mut at = 0;

        while at < all.len() {
            let former = self
                .reader
                .former
                .iter()
                .filter(|own| own.now == all[at])
                .map(|own| own.name.as_str());
            let new: Vec<_> = former.filter(|name| !all.contains(name)).collect();

            all.extend(new);
            at += 1;
        }

        all
    }

    /// `targets` are gone with `CASCADE`, and with them the views, routines
    /// and triggers that depend on one. What else is of the type of one, or
    /// calls one, went along or lost its value, and can't be followed.
    pub(super) fn take_along(
        &mut self,
        by: &M,
        targets: Vec<Target>,
    ) -> Result<(), FoldErrorKind<M>> {
        let gone = match self.mode {
            Mode::Fold => self.certainly_along(by, targets)?,
            Mode::Check => self.possibly_along(targets),
        };
        let mut rows = Vec::new();
        let mut names = Vec::new();

        for target in &gone {
            match target {
                Target::Relation(name) => rows.push(name.name.as_str()),
                Target::Column { .. } | Target::Key(_) => {}
                _ => names.push(target.name()),
            }
        }

        if self.is_of(&rows)
            || self.is_named(&names)
            || self.calls_unknown()
            || self.is_rested_on(&names, &gone)
        {
            self.unreadable()?;
        }

        Ok(())
    }

    /// Drops all that depends on `targets`, and gives it with them. It is
    /// refused if something only may.
    fn certainly_along(
        &mut self,
        by: &M,
        targets: Vec<Target>,
    ) -> Result<Vec<Target>, FoldErrorKind<M>> {
        let mut gone = targets;
        let mut at = 0;
        let mut maybe = Vec::new();

        while at < gone.len() {
            for (key, depends) in self.dependents(&gone[at]) {
                if depends == Depends::Maybe {
                    maybe.push(key);
                } else {
                    gone.push(self.target(&key));
                    self.remove(by, key);
                }
            }

            at += 1;
        }

        let living = &self.reader.objects.living;

        if maybe
            .iter()
            .any(|key| living.iter().any(|own| own.key == *key))
        {
            self.unreadable()?;
        }

        Ok(gone)
    }

    /// What depends on `target`, or may.
    fn dependents(&self, target: &Target) -> Vec<(Key, Depends)> {
        let known = self.with_former([target.name()]);

        self.reader
            .objects
            .living
            .iter()
            .filter(|own| matches!(own.key.kind, Kind::Object(_)))
            .map(|own| (own, own.links.depends(&own.key, target, &known)))
            .filter(|(_, depends)| *depends != Depends::No)
            .map(|(own, depends)| (own.key.clone(), depends))
            .collect()
    }

    /// Makes all uncertain that may depend on `targets`, and gives it with
    /// them.
    fn possibly_along(&mut self, targets: Vec<Target>) -> Vec<Target> {
        let mut gone = targets;
        let mut at = 0;
        let mut taken = vec![false; self.reader.objects.living.len()];

        while at < gone.len() {
            let known = self.with_former([gone[at].name()]);
            let along: Vec<_> = self
                .reader
                .objects
                .living
                .iter()
                .enumerate()
                .filter(|&(own, _)| !taken[own])
                .filter(|(_, own)| own.links.may_depend(&own.key, &known))
                .map(|(own, object)| (own, self.target(&object.key)))
                .collect();

            for (own, target) in along {
                taken[own] = true;
                gone.push(target);
            }

            at += 1;
        }

        for (own, _) in self
            .reader
            .objects
            .living
            .iter_mut()
            .zip(taken)
            .filter(|(_, taken)| *taken)
        {
            own.made.doubt();
        }

        gone
    }

    /// Whether an operator, a cast or the like was made with one of `names`, so
    /// that it goes along, and something is left beside `gone` that may use it.
    fn is_rested_on(&self, names: &[&str], gone: &[Target]) -> bool {
        let known = self.with_former(names.iter().copied());
        let rests = self
            .reader
            .resting
            .iter()
            .any(|own| known.contains(&own.as_str()));
        let left = |key: &Key| {
            !gone
                .iter()
                .any(|target| matches!(target, Target::Routine { key: own, .. } if own == key))
        };

        rests
            && (self.expressions().next().is_some()
                || self
                    .reader
                    .objects
                    .living
                    .iter()
                    .any(|own| own.key.has_code() && left(&own.key)))
    }

    /// Whether a column is of the type of a row of one of `relations`, or an
    /// expression names one.
    fn is_of(&self, relations: &[&str]) -> bool {
        let known = self.with_former(relations.iter().copied());
        let typed = self
            .every_column()
            .filter_map(|column| column.uses.as_ref())
            .any(|used| known.contains(&used.ty.name.as_str()));

        typed
            || self
                .expressions()
                .any(|text| known.iter().any(|name| mentions(text, name)))
    }

    /// Whether a query may change the schema through what it calls. One of
    /// PostgreSQL's own functions may be another that SQL made, if that has
    /// the same name.
    pub(super) fn may_change(&self, called: &Called) -> bool {
        match called {
            Called::BuiltIn(names) => names
                .iter()
                .any(|name| self.reader.objects.routines().any(|own| own == *name)),
            Called::Unknown => true,
        }
    }

    /// Whether an expression calls a function that is only known by its name,
    /// when checking: another than the migrations may have made it.
    fn calls_unknown(&self) -> bool {
        let known = |name: &str| {
            postgres::is_known_call(name) || self.reader.objects.routines().any(|own| own == name)
        };

        self.mode == Mode::Check && self.expressions().flat_map(calls).any(|name| !known(&name))
    }
}
