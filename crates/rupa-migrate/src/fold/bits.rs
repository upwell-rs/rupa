//! The bits a set of an enum keeps for its labels on PostgreSQL and SQLite.
//!
//! No database keeps them, so they are worked out here, for every way of
//! folding: what an enum of the application says of itself (its
//! discriminants) counts most, then the order the migrations added the labels
//! in, then a label's position. A bit two enums of the application say
//! differently is contradicted, which is never settled in silence.

use rupa_core::custom::CustomType;

use super::Context;
use super::labels::LabelChange;
use super::names::{Name, Qualified};
use super::parts::TypeBody;
use crate::Engine;

/// The bits of sets PostgreSQL's `BIT(64)` and SQLite's `INTEGER` hold.
const SET_BITS: u32 = 64;

/// What tells the bit of a label, the least trusted first.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Told {
    /// Its position when the enum was made.
    Position,
    /// It was added later, so it has the next bit.
    Order,
    /// An enum of the application.
    Enum,
}

/// A label and its bit.
#[derive(Debug, Clone, PartialEq, Eq)]
struct LabelBit {
    label: String,
    bit: u32,
    told: Told,
}

/// Why the bits of an enum aren't certain.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BitDoubt {
    /// What the migrations say of the label's bit is contradicted.
    Contradicted(String),
    /// No migration that can be read tells when the label was added, though
    /// one was there before the snapshot the schema starts from.
    Untold(String),
}

impl BitDoubt {
    /// The label whose bit isn't certain.
    pub fn label(&self) -> &str {
        match self {
            Self::Contradicted(label) | Self::Untold(label) => label,
        }
    }
}

/// The bits of the labels of an enum.
#[derive(Debug, Clone)]
pub(super) struct EnumBits {
    ty: Qualified,
    labels: Vec<LabelBit>,
    doubt: Option<BitDoubt>,
}

impl EnumBits {
    /// The enum `ty` as it is made, with the positions of `labels` as bits.
    fn new<'l>(ty: Name<'_>, labels: impl IntoIterator<Item = &'l str>) -> Self {
        Self {
            ty: ty.into(),
            labels: (0..)
                .zip(labels)
                .map(|(bit, label)| LabelBit {
                    label: label.to_owned(),
                    bit,
                    told: Told::Position,
                })
                .collect(),
            doubt: None,
        }
    }

    /// Whether the enum is `name`. The steps may name one with its schema and
    /// without it.
    fn is(&self, engine: Engine, name: Name<'_>) -> bool {
        self.ty
            .ty()
            .at_home(engine)
            .is(engine, name.at_home(engine))
    }

    fn find(&self, label: &str) -> Option<&LabelBit> {
        self.labels.iter().find(|own| own.label == label)
    }

    /// Gives `label` the next bit, wherever it is put, unless it has one.
    fn add(&mut self, label: &str) {
        if self.find(label).is_some() {
            return;
        }

        self.labels.push(LabelBit {
            label: label.to_owned(),
            bit: self.labels.iter().map(|own| own.bit + 1).max().unwrap_or(0),
            told: Told::Order,
        });
    }

    fn change(&mut self, change: LabelChange<'_>) {
        match change {
            LabelChange::Add { label, .. } => self.add(label),
            LabelChange::Rename { from, to } if from != to => {
                let known = self.find(to).is_some();

                if known {
                    self.labels.retain(|own| own.label != from);
                } else if let Some(own) = self.labels.iter_mut().find(|own| own.label == from) {
                    to.clone_into(&mut own.label);
                }
            }
            LabelChange::Rename { .. } => {}
        }
    }

    /// Takes what the enum `ty` of a step says: its bits if it has any, and
    /// otherwise only that its labels are there.
    fn hear(&mut self, ty: &CustomType) {
        let Some(bits) = said(ty) else {
            return ty.labels().iter().for_each(|label| self.add(label));
        };

        for (label, bit) in ty.labels().iter().zip(bits) {
            self.tell(LabelBit {
                label: (*label).to_owned(),
                bit,
                told: Told::Enum,
            });
        }
    }

    /// Takes `told`, which an enum says of its label. Another enum that says
    /// something else is contradicted.
    fn tell(&mut self, told: LabelBit) {
        match self.labels.iter_mut().find(|own| own.label == told.label) {
            Some(own) if own.told != Told::Enum => *own = told,
            Some(own) if own.bit != told.bit => {
                self.doubt = Some(BitDoubt::Contradicted(told.label));
            }
            Some(_) => {}
            None => self.labels.push(told),
        }
    }

    /// Takes from `covered`, the same enum as the migrations before a
    /// snapshot left it, the bits the snapshot doesn't say: it lists the
    /// labels, but not in which order they were added.
    fn adopt(&mut self, covered: Option<&Self>) {
        let mut unsaid = false;

        for own in &mut self.labels {
            let before = covered.and_then(|covered| covered.find(&own.label));

            unsaid |= own.told != Told::Enum;

            match (own.told, before) {
                (Told::Enum, Some(before)) if before.told == Told::Enum => {
                    if before.bit != own.bit {
                        self.doubt = Some(BitDoubt::Contradicted(own.label.clone()));
                    }
                }
                (Told::Enum, _) => {}
                (_, Some(before)) => own.clone_from(before),
                (_, None) => self.doubt = Some(BitDoubt::Untold(own.label.clone())),
            }
        }

        if unsaid && let Some(doubt) = covered.and_then(|covered| covered.doubt.clone()) {
            self.doubt = Some(doubt);
        }
    }

    /// The bit of each of `labels`, and why they aren't certain, if they
    /// aren't.
    fn of<'l>(&self, labels: impl IntoIterator<Item = &'l str>) -> (Vec<u32>, Option<BitDoubt>) {
        let mut bits = Vec::new();
        let mut doubt = self.doubt.clone();

        for (position, label) in (0..).zip(labels) {
            let bit = match self.find(label) {
                Some(own) => own.bit,
                None => {
                    doubt.get_or_insert_with(|| BitDoubt::Untold(label.to_owned()));

                    position
                }
            };

            if bits.contains(&bit) {
                doubt.get_or_insert_with(|| BitDoubt::Contradicted(label.to_owned()));
            }

            bits.push(bit);
        }

        (bits, doubt)
    }
}

impl<M: Clone> Context<M> {
    /// Starts the bits of the type `name`, which is made of `body`, if it is an
    /// enum.
    pub(super) fn number_labels(&mut self, name: Name<'_>, body: &TypeBody<M>) {
        self.forget_bits(name);

        if let TypeBody::Enum(labels) = body {
            let labels = labels.iter().map(|label| label.name.as_str());

            self.bits.push(EnumBits::new(name, labels));
        }
    }

    /// Takes what the enum `ty`, which a step uses as `name`, says of its
    /// bits.
    pub(super) fn hear_bits(&mut self, name: Name<'_>, ty: &CustomType) {
        let engine = self.engine;

        if ty.labels().is_empty() {
            return;
        }

        if self.bits_of(name).is_none() {
            self.bits
                .push(EnumBits::new(name, ty.labels().iter().copied()));
        }

        if let Some(own) = self.bits.iter_mut().find(|own| own.is(engine, name)) {
            own.hear(ty);
        }
    }

    pub(super) fn change_bits(&mut self, name: Name<'_>, change: LabelChange<'_>) {
        let engine = self.engine;

        if let Some(own) = self.bits.iter_mut().find(|own| own.is(engine, name)) {
            own.change(change);
        }
    }

    pub(super) fn rename_bits(&mut self, name: Name<'_>, to: Name<'_>) {
        let engine = self.engine;

        if name.at_home(engine).is(engine, to.at_home(engine)) {
            return;
        }

        self.forget_bits(to);

        if let Some(own) = self.bits.iter_mut().find(|own| own.is(engine, name)) {
            own.ty = to.into();
        }
    }

    /// Forgets the enum `name`, since another takes the name. One that is
    /// only dropped keeps its bits, which PostgreSQL's set columns still hold.
    fn forget_bits(&mut self, name: Name<'_>) {
        let engine = self.engine;

        self.bits.retain(|own| !own.is(engine, name));
    }

    /// Takes the bits of the enums from `covered`, the schema the migrations
    /// before a snapshot left, which this one starts from.
    pub(super) fn adopt_bits(&mut self, covered: &Self) {
        let engine = self.engine;

        for own in &mut self.bits {
            let before = covered
                .bits
                .iter()
                .find(|before| before.is(engine, own.ty.ty()));

            own.adopt(before);
        }

        for before in &covered.bits {
            let name = self.canonical(before.ty.ty());

            if self.bits_of(name).is_none() {
                self.bits.push(EnumBits {
                    ty: name.into(),
                    ..before.clone()
                });
            }
        }
    }

    /// The bit of each of `labels` of the enum `name`, and why they aren't
    /// certain, if they aren't.
    pub(super) fn label_bits<'l>(
        &self,
        name: Name<'_>,
        labels: impl IntoIterator<Item = &'l str> + Clone,
    ) -> (Vec<u32>, Option<BitDoubt>) {
        match self.bits_of(name) {
            Some(own) => own.of(labels),
            None => EnumBits::new(name, labels.clone()).of(labels),
        }
    }

    fn bits_of(&self, name: Name<'_>) -> Option<&EnumBits> {
        self.bits.iter().find(|own| own.is(self.engine, name))
    }
}

/// The bits `ty` says a set of it keeps, if it can be in a set.
pub(super) fn said(ty: &CustomType) -> Option<Vec<u32>> {
    ty.bits()?
        .iter()
        .map(|&bit| u32::try_from(bit).ok().filter(|&bit| bit < SET_BITS))
        .collect()
}
