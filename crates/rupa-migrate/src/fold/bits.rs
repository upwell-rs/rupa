//! The bits a set keeps for the labels of an enum on PostgreSQL and SQLite.
//!
//! No database keeps them, so they are worked out: what an enum of the
//! application says of itself (its discriminants) counts most, then the order
//! the migrations added the labels in, then a label's position. What two of
//! them say differently of stored sets is contradicted, and what none of them
//! says is untold. Neither is ever settled in silence.

use rupa_core::custom::CustomType;

use super::label_bit::{BitDoubt, Kept, LabelBit, Told};
use super::labels::LabelChange;

/// The bits of sets PostgreSQL's `BIT(64)` and SQLite's `INTEGER` hold.
const SET_BITS: u32 = 64;

/// The bits of the labels of an enum, in the order they became known.
#[derive(Debug, Clone)]
pub(super) struct LabelBits {
    pub(super) labels: Vec<LabelBit>,
    /// The epoch all labels are known in; `None` if that is long past.
    since: Option<u32>,
    /// Whether SQL may have copied sets with these bits to where the fold
    /// doesn't see them.
    pub(super) copied: bool,
}

impl LabelBits {
    /// An enum as it is made in `epoch`, with the positions of `labels` as
    /// bits.
    pub(super) fn new<'l>(labels: impl IntoIterator<Item = &'l str>, epoch: u32) -> Self {
        Self {
            labels: (0..)
                .zip(labels)
                .map(|(bit, label)| LabelBit {
                    label: label.to_owned(),
                    bit,
                    told: Told::Position,
                    contradicted: false,
                })
                .collect(),
            since: Some(epoch),
            copied: false,
        }
    }

    /// What sets of this enum keep, as it is known in `epoch`, once another
    /// one takes its name. No row has a label the enum was only to get, unless
    /// a migration that can't be read may have added it.
    pub(super) fn kept(self, epoch: u32) -> Kept {
        let gap = self.has_gap(epoch);
        let mut labels = self.labels;

        labels.retain(|own| own.told != Told::Listed);

        Kept { labels, gap }
    }

    /// Whether a migration that can't be read may have added labels by
    /// `epoch`.
    pub(super) fn has_gap(&self, epoch: u32) -> bool {
        self.since != Some(epoch) || self.is_unsure()
    }

    /// Whether there may be labels that no one is certain of.
    pub(super) fn is_unsure(&self) -> bool {
        self.labels
            .iter()
            .any(|own| matches!(own.told, Told::Untold | Told::Unsure))
    }

    /// Counts what is known in `epoch` as known in `now`, the epoch of
    /// another schema.
    pub(super) fn move_to(&mut self, epoch: u32, now: u32) {
        self.since = (!self.has_gap(epoch)).then_some(now);
    }

    fn position(&self, label: &str) -> Option<usize> {
        self.labels.iter().position(|own| own.label == label)
    }

    pub(super) fn find(&self, label: &str) -> Option<&LabelBit> {
        self.position(label).map(|at| &self.labels[at])
    }

    /// Forgets the label at `at`, which wasn't there. Those numbered after it
    /// take the bit before theirs.
    fn unlist(&mut self, at: usize) {
        let gone = self.labels.remove(at);
        let mut free = gone.bit;

        if gone.is_listed() {
            return self.number_listed();
        }

        while let Some(next) = self
            .labels
            .iter_mut()
            .find(|own| own.bit == free + 1 && !matches!(own.told, Told::Enum | Told::Position))
        {
            next.bit = free;
            free += 1;
        }
    }

    /// Gives `label` the next bit, wherever it is put, unless it has one. One
    /// that was only listed is really added now. Which bit is next isn't
    /// certain while that of another label isn't.
    fn add(&mut self, label: &str, told: Told) {
        match self.position(label) {
            Some(at) if self.labels[at].is_listed() || self.labels[at].told == Told::Untold => {
                self.unlist(at);
            }
            Some(_) => return,
            None => {}
        }

        let told = if self.labels.iter().any(|own| own.told == Told::Untold) {
            Told::Untold
        } else {
            told
        };

        self.push(label, told);
    }

    fn push(&mut self, label: &str, told: Told) {
        self.labels.push(LabelBit {
            label: label.to_owned(),
            bit: self.next(),
            told,
            contradicted: false,
        });
        self.number_listed();
    }

    /// The bit of a label that is added now.
    fn next(&self) -> u32 {
        self.labels
            .iter()
            .filter(|own| !own.is_listed())
            .map(|own| own.bit + 1)
            .max()
            .unwrap_or(0)
    }

    /// Numbers the labels that are only listed after all others.
    pub(super) fn number_listed(&mut self) {
        let next = self.next();
        let listed = self.labels.iter_mut().filter(|own| own.is_listed());

        for (bit, own) in (next..).zip(listed) {
            own.bit = bit;
        }
    }

    /// Makes `change`, a step in `told`'s place among the others.
    pub(super) fn change(&mut self, change: LabelChange<'_>, told: Told) {
        match change {
            LabelChange::Add { label, .. } => self.add(label, told),
            LabelChange::Rename { from, to } if from != to => self.rename(from, to),
            LabelChange::Rename { .. } => {}
        }
    }

    /// Renames `from`. Where `to` is known, the two are one label from here
    /// on: an enum of the application may have had it before the step ran, and
    /// one that only listed it tells nothing of its bit.
    fn rename(&mut self, from: &str, to: &str) {
        let Some(at) = self.position(from) else {
            return self.find_renamed(to);
        };
        let mut old = self.labels[at].clone();

        to.clone_into(&mut old.label);

        let Some(known) = self.position(to) else {
            self.labels[at] = old;

            return;
        };
        let new = &mut self.labels[known];

        if new.is_listed() {
            self.labels[at] = old;

            return self.unlist(known);
        }

        if old.is_listed() {
            return self.unlist(at);
        }

        if new.told == Told::Enum && old.told != Told::Enum {
            new.contradicted |= old.contradicted;
        } else {
            new.join(&old);
        }

        self.labels.remove(at);
    }

    /// Notes that a label no one knew of is `label` now. If an enum only listed
    /// that, it is there, but its bit is any.
    fn find_renamed(&mut self, label: &str) {
        for own in &mut self.labels {
            if own.label == label && own.is_listed() {
                own.told = Told::Untold;
            }
        }
    }

    /// Notes that `label`, which a step added unless it was there, may have
    /// been, if a migration that can't be read may have added it.
    #[cfg(feature = "schema")]
    pub(super) fn doubt_added(&mut self, label: &str) {
        for own in &mut self.labels {
            if own.label == label && own.told == Told::Unread {
                own.told = Told::Untold;
            }
        }
    }

    /// Takes what the enum `ty` of a step in `epoch` says: its bits if it has
    /// any, and otherwise only that its labels are there, those that aren't
    /// known yet as `told`.
    pub(super) fn hear(&mut self, ty: &CustomType, epoch: u32, told: Told) {
        let labels = ty.labels();
        let known = labels.iter().all(|label| self.find(label).is_some());
        let told = if self.has_gap(epoch) {
            Told::Unsure
        } else {
            told
        };

        for own in &mut self.labels {
            if own.told == Told::Unread && !known {
                own.told = Told::Untold;
            }
        }

        match said(ty) {
            Some(bits) => {
                for (label, bit) in labels.iter().zip(bits) {
                    self.tell(label, bit);
                }
            }
            None => {
                for label in labels {
                    if self.find(label).is_none() {
                        self.push(label, told);
                    }
                }
            }
        }
    }

    /// Takes the `bit` an enum says of its `label`. Another enum that says
    /// something else is contradicted.
    fn tell(&mut self, label: &str, bit: u32) {
        match self.position(label).map(|at| &mut self.labels[at]) {
            Some(own) if own.told == Told::Enum => own.contradicted |= own.bit != bit,
            Some(own) => {
                own.bit = bit;
                own.told = Told::Enum;
            }
            None => self.labels.push(LabelBit {
                label: label.to_owned(),
                bit,
                told: Told::Enum,
                contradicted: false,
            }),
        }

        self.number_listed();
    }

    /// Takes the bits an enum of the application said in `before`, which only
    /// columns named until a step made the type.
    pub(super) fn tell_as(&mut self, before: &Self) {
        for own in before.labels.iter().filter(|own| own.told == Told::Enum) {
            self.tell(&own.label, own.bit);
        }
    }

    /// Counts nothing that was told so far.
    pub(super) fn doubt(&mut self) {
        self.since = None;

        self.labels.iter_mut().for_each(LabelBit::doubt);
    }

    /// The bits where the database shows all labels the enum has.
    pub(super) fn shown(&self) -> Self {
        let mut shown = self.clone();

        for own in &mut shown.labels {
            if own.told == Told::Unread {
                own.told = Told::Order;
            }
        }

        shown
    }

    /// Takes `kept`, the bits that stored sets which are now of this enum
    /// have from the one before it, of which `labels` are left. One that is
    /// gone is contradicted unless its bit is certain: the sets may still have
    /// it. One that is new is untold if they may have its bit from a label no
    /// one knows of.
    pub(super) fn join<'l>(
        &mut self,
        kept: &Kept,
        labels: impl IntoIterator<Item = &'l str> + Clone,
    ) {
        for own in &mut self.labels {
            if kept.gap && kept.labels.iter().all(|old| old.label != own.label) {
                own.doubt();
            }
        }

        for old in &kept.labels {
            match self.position(&old.label) {
                Some(at) => {
                    let own = &mut self.labels[at];

                    own.join(old);
                    own.contradicted |= !labels.clone().into_iter().any(|label| label == old.label);
                }
                None => self.labels.push(LabelBit {
                    contradicted: true,
                    ..old.clone()
                }),
            }
        }
    }

    /// The bit of each of `labels`, and why they aren't certain, if they
    /// aren't.
    pub(super) fn of<'l>(
        &self,
        labels: impl IntoIterator<Item = &'l str>,
    ) -> (Vec<u32>, Option<BitDoubt>) {
        let mut bits = Vec::new();
        let mut untold = None;
        let mut taken = None;

        for (position, label) in (0..).zip(labels) {
            let own = self.find(label).filter(|own| !own.is_untold());

            match own {
                Some(own) if self.is_shared(own) => taken = Some(label),
                Some(_) => {}
                None => untold = Some(label),
            }

            bits.push(self.find(label).map_or(position, |own| own.bit));
        }

        let contradicted = self
            .labels
            .iter()
            .rfind(|own| own.contradicted)
            .map(|own| own.label.as_str());
        let doubt = contradicted
            .map(|label| BitDoubt::Contradicted(label.to_owned()))
            .or_else(|| untold.map(|label| BitDoubt::Untold(label.to_owned())))
            .or_else(|| taken.map(|label| BitDoubt::Contradicted(label.to_owned())));

        (bits, doubt)
    }

    /// Whether another label is told to have the bit of `own` too.
    fn is_shared(&self, own: &LabelBit) -> bool {
        self.labels
            .iter()
            .any(|other| other.label != own.label && other.bit == own.bit && !other.is_untold())
    }
}

/// The bits `ty` says a set of it keeps, if it can be in a set.
fn said(ty: &CustomType) -> Option<Vec<u32>> {
    ty.bits()?
        .iter()
        .map(|&bit| u32::try_from(bit).ok().filter(|&bit| bit < SET_BITS))
        .collect()
}
