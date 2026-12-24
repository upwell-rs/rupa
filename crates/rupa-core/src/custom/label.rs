//! [`EnumLabel`]: a value of an enum column.

use std::hash::{Hash, Hasher};

use super::CustomType;

/// A value of an enum column: one label of its [`CustomType`].
///
/// It points at the type and at the label's text there, so making, copying
/// and binding one allocates nothing. Two are equal when both the types and
/// the labels are.
#[derive(Debug, Clone, Copy)]
pub struct EnumLabel {
    ty: &'static CustomType,
    label: &'static str,
    position: u32,
}

impl EnumLabel {
    /// The label of `ty` at `position`, counted from 0.
    ///
    /// # Panics
    ///
    /// If `ty` has no such label; in a `const`, that is a compile error.
    pub const fn new(ty: &'static CustomType, position: u32) -> Self {
        let labels = ty.labels();

        assert!(
            (position as usize) < labels.len(),
            "the type has no label at this position"
        );

        Self {
            ty,
            label: labels[position as usize],
            position,
        }
    }

    /// The label of `ty` that reads `text` exactly, if it has one.
    pub fn find(ty: &'static CustomType, text: &str) -> Option<Self> {
        ty.labels()
            .iter()
            .zip(0..)
            .find(|(label, _)| **label == text)
            .map(|(&label, position)| Self {
                ty,
                label,
                position,
            })
    }

    /// The label's text, as the database stores it.
    pub const fn as_str(self) -> &'static str {
        self.label
    }

    /// The label's position among the type's labels, from 0.
    pub const fn position(self) -> u32 {
        self.position
    }

    /// The type the label belongs to.
    pub const fn ty(self) -> &'static CustomType {
        self.ty
    }
}

impl PartialEq for EnumLabel {
    fn eq(&self, other: &Self) -> bool {
        self.position == other.position && self.ty.is(other.ty)
    }
}

impl Eq for EnumLabel {}

impl Hash for EnumLabel {
    fn hash<H: Hasher>(&self, state: &mut H) {
        self.label.hash(state);
    }
}
