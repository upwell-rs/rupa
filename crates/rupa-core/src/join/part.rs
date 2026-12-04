//! Where a model's column field finds its table among the rows: the
//! position of an entity in a row tuple ([`PartOf`]), and whether a field
//! of its shape may read it ([`Admits`]).

use crate::At;
use crate::ir::SourceId;

/// Slot kind for [`PartOf`]: the entity is inner-joined (or the first source).
#[derive(Debug, Clone, Copy)]
pub struct Inner;

/// Slot kind for [`PartOf`]: the entity is left-joined, so its columns may be
/// `NULL`.
#[derive(Debug, Clone, Copy)]
pub struct Left;

/// Field shape for [`Admits`]: a field type that isn't an `Option`.
#[derive(Debug, Clone, Copy)]
pub struct Plain;

/// Field shape for [`Admits`]: an `Option` field.
#[derive(Debug, Clone, Copy)]
pub struct Opt;

/// The row type `Self` (a tuple of [`JoinPart`](crate::join::JoinPart)s) has an `E` part at position
/// `I`, of kind `N`: [`Inner`] for `E`, [`Left`] for `Option<E>`. Inferred.
#[diagnostic::on_unimplemented(
    message = "`{E}` is not a source here",
    note = "a table named by type is the base or a table joined before it (in a model, a global join); a table joined under an alias is read through the alias (`alias::column`)"
)]
pub trait PartOf<E, I, N> {
    /// The source of the `E` part.
    const ID: SourceId;
}

macro_rules! part_of {
    ($( ($($before:ident),*) $p:literal ($($after:ident),*) );* $(;)?) => {$(
        impl<E, $($before,)* $($after,)*> PartOf<E, At<$p>, Inner> for ($($before,)* E, $($after,)*) {
            const ID: SourceId = SourceId($p);
        }
        impl<E, $($before,)* $($after,)*> PartOf<E, At<$p>, Left>
            for ($($before,)* Option<E>, $($after,)*)
        {
            const ID: SourceId = SourceId($p);
        }
    )*};
}

each_position!(part_of; [] [R0 0 R1 1 R2 2 R3 3 R4 4 R5 5 R6 6 R7 7 R8 8 R9 9 R10 10 R11 11 R12 12 R13 13 R14 14 R15 15]);

/// A slot kind `Self` that can fill a field of shape `F`: anything fits an
/// `Option` field, but only an inner-joined entity fits a plain one.
#[diagnostic::on_unimplemented(
    message = "a field from a left-joined entity must be an `Option`",
    note = "the entity's columns are `NULL` when the left join finds no match"
)]
pub trait Admits<F> {}
impl Admits<Plain> for Inner {}
impl Admits<Opt> for Inner {}
impl Admits<Opt> for Left {}

/// Never a slot kind ([`PartOf`] only yields [`Inner`] or [`Left`]). It
/// exists so that `Admits` never has a single impl for a field shape: with
/// one, the compiler would infer the slot kind from it, and a plain field of
/// an entity joined twice (`(Item, Option<Item>)`) would silently pick the
/// inner source instead of being ambiguous. Only `PartOf` decides the slot.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub enum NoSlot {}
impl Admits<Plain> for NoSlot {}
impl Admits<Opt> for NoSlot {}
