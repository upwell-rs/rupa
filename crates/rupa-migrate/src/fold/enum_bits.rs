//! An enum with a name whose sets have bits, what there is of it, and which
//! columns are of it.

use rupa_core::custom::CustomType;

use super::bits::LabelBits;
use super::label_bit::Told;
use super::names::{Name, Qualified};
use super::parts::{Form, TypeUse};
use crate::Engine;

/// The bits of an enum with a name.
#[derive(Debug, Clone)]
pub(super) struct EnumBits {
    pub(super) ty: Qualified,
    pub(super) bits: LabelBits,
    pub(super) life: Life,
}

/// What there is of an enum with a name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Life {
    /// Only columns name it, before any step made it.
    Named,
    /// Only columns named it whose tables this migration dropped. SQL may make
    /// one of them again.
    Remade,
    /// A step made it.
    Made,
    /// A step dropped it. Then only its sets still have its bits.
    Dropped,
}

impl EnumBits {
    /// Whether the enum is `name`. The steps may name one with its schema and
    /// without it.
    pub(super) fn is(&self, engine: Engine, name: Name<'_>) -> bool {
        is_home(engine, self.ty.ty(), name)
    }

    /// Takes what the enum `ty` of a step in `epoch` says of its bits. A label
    /// that a type which a step made doesn't have is only to come. A migration
    /// that can't be read may have made a type that only columns name, with
    /// labels in an order no one knows.
    pub(super) fn hear(&mut self, ty: &CustomType, epoch: u32) {
        let told = match self.life {
            Life::Made => Told::Listed,
            Life::Named | Life::Remade if epoch > 0 => Told::Unsure,
            _ => Told::Order,
        };

        self.bits.hear(ty, epoch, told);
    }
}

/// Whether `a` and `b` name one type of `engine` by default.
pub(super) fn is_home(engine: Engine, a: Name<'_>, b: Name<'_>) -> bool {
    a.at_home(engine).is(engine, b.at_home(engine))
}

impl TypeUse {
    /// Whether this is a use of `ty`. A set doesn't name its type, so there
    /// the default schema makes no difference.
    pub(super) fn is_of(&self, engine: Engine, ty: Name<'_>) -> bool {
        self.name().is(engine, ty) || self.is_set_of(engine, ty)
    }

    pub(super) fn is_set_of(&self, engine: Engine, ty: Name<'_>) -> bool {
        self.form == Form::Set && is_home(engine, self.name(), ty)
    }
}
