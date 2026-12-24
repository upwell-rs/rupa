//! A change of the labels of an enum, from a plan step or from SQL.

use rupa_core::schema::{TypeChange, ValuePosition};

/// Changes the labels of an enum.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum LabelChange<'a> {
    /// Adds one.
    Add { label: &'a str, place: Place<'a> },
    /// Renames one.
    Rename { from: &'a str, to: &'a str },
}

/// Where a new label goes among the others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Place<'a> {
    /// After all of them.
    Last,
    /// Right before this one.
    Before(&'a str),
    /// Right after this one.
    After(&'a str),
}

impl LabelChange<'static> {
    /// What the step `change` does to labels; `None` if it is another change.
    pub(super) fn planned(change: &TypeChange) -> Option<Self> {
        match *change {
            TypeChange::AddValue { value, position } => Some(Self::Add {
                label: value,
                place: match position {
                    ValuePosition::Last => Place::Last,
                    ValuePosition::Before(label) => Place::Before(label),
                    ValuePosition::After(label) => Place::After(label),
                    _ => return None,
                },
            }),
            TypeChange::RenameValue { from, to } => Some(Self::Rename { from, to }),
            _ => None,
        }
    }
}

impl<'a> LabelChange<'a> {
    /// `labels` after the change, or the label it names that isn't one of
    /// them. A label that is there already stays where it is: the column was
    /// created with it.
    pub(super) fn applied(self, labels: &[String]) -> Result<Vec<String>, &'a str> {
        let mut labels = labels.to_vec();
        let position = |label: &'a str| labels.iter().position(|own| own == label).ok_or(label);

        match self {
            Self::Add { label, place } if position(label).is_err() => {
                let index = match place {
                    Place::Before(beside) => position(beside)?,
                    Place::After(beside) => position(beside)? + 1,
                    Place::Last => labels.len(),
                };

                labels.insert(index, label.to_owned());
            }
            Self::Rename { from, to } if from != to => match (position(from), position(to)) {
                (Ok(old), Err(_)) => to.clone_into(&mut labels[old]),
                (Ok(old), Ok(_)) => drop(labels.remove(old)),
                (Err(_), Ok(_)) => {}
                (Err(missing), Err(_)) => return Err(missing),
            },
            Self::Add { .. } | Self::Rename { .. } => {}
        }

        Ok(labels)
    }
}
