//! The bit of one label, what tells it, and why it may not be certain.

use super::labels::LabelChange;

/// What tells the bit of a label.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Told {
    /// Nothing: the bit is only a free one.
    Untold,
    /// A step added it after a migration that can't be read, which may have
    /// added others before it.
    Unread,
    /// An enum without bits lists it, though the type doesn't have it yet. It
    /// comes after all labels the type has, until a step adds it.
    Listed,
    /// The same after a migration that can't be read, which may have added it.
    Unsure,
    /// Its position when the enum was made.
    Position,
    /// It was added later, so it has the next bit.
    Order,
    /// An enum of the application.
    Enum,
}

/// A label and its bit.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct LabelBit {
    pub(super) label: String,
    pub(super) bit: u32,
    pub(super) told: Told,
    /// Whether stored sets may keep another bit for it too.
    pub(super) contradicted: bool,
}

impl LabelBit {
    pub(super) const fn is_untold(&self) -> bool {
        matches!(self.told, Told::Untold | Told::Unread | Told::Unsure)
    }

    /// Whether an enum only lists it, so that its bit is no more than the one
    /// it would have if it were added next.
    pub(super) const fn is_listed(&self) -> bool {
        matches!(self.told, Told::Listed | Told::Unsure)
    }

    /// Counts nothing that was told of the bit.
    pub(super) const fn doubt(&mut self) {
        self.told = if self.is_listed() {
            Told::Unsure
        } else {
            Told::Untold
        };
    }

    /// Takes what `other` tells of the same label in stored sets.
    pub(super) fn join(&mut self, other: &Self) {
        self.contradicted |= other.contradicted;

        if self.is_untold() || other.is_untold() {
            self.doubt();
        } else {
            self.contradicted |= self.bit != other.bit;
        }
    }
}

/// Why the bits of an enum aren't certain.
#[derive(Debug, Clone, PartialEq, Eq)]
#[non_exhaustive]
pub enum BitDoubt {
    /// What the migrations say of the label's bit is contradicted.
    Contradicted(String),
    /// No migration that can be read tells when the label was added, though
    /// one that can't, or that a snapshot stands for, was there.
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

/// The bits stored sets have from the enums that had the name before.
#[derive(Debug, Clone, Default)]
pub(super) struct Kept {
    pub(super) labels: Vec<LabelBit>,
    /// Whether one of those enums may have had more labels, which a migration
    /// that can't be read added.
    pub(super) gap: bool,
}

impl Kept {
    /// Adds `more`, what the sets have from another enum.
    pub(super) fn extend(&mut self, more: Self) {
        self.gap |= more.gap;

        for own in more.labels {
            if !self.labels.contains(&own) {
                self.labels.push(own);
            }
        }
    }

    /// Renames the label that `change` renames. If there is a bit for the new
    /// name already, the label has both.
    pub(super) fn rename(&mut self, change: LabelChange<'_>) {
        if let LabelChange::Rename { from, to } = change {
            for own in self.labels.iter_mut().filter(|own| own.label == from) {
                to.clone_into(&mut own.label);
            }
        }
    }
}
