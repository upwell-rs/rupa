//! The declaration of a `#[loaded]` field, as `#[derive(Model)]` writes it:
//! [`LoadField`], and [`Loaded`] that implements it.

use crate::error::ResultError;
use crate::ir::{ExprNode, Select};
use crate::query::Query;

use super::super::traits::Part;
use super::{Keys, Level, child_select, field, link_pairs};

/// One `#[loaded]` field of the model `P`, as `#[derive(Model)]` declares
/// it in [`Part::LOADS`]. Generated code's; not public API.
#[doc(hidden)]
pub trait LoadField<P>: Sync {
    /// The relation's columns, paired: the parent's first, the child's
    /// second.
    fn link(&self) -> Vec<(&'static str, &'static str)>;

    /// The select of the children of every parent, with the field's filter.
    fn children(&self) -> Select;

    /// Starts loading the field of `parents` parents, whose link values
    /// are `keys`; `None` when no parent has a key to load.
    fn begin(&'static self, keys: Keys<'_>) -> Result<Option<Box<dyn Level<P>>>, ResultError>;
}

/// A `#[loaded]` field of `P` holding `C` rows: the relation that links
/// them, the select of the children, how many each parent keeps and where
/// they go. Generated code's; not public API.
#[doc(hidden)]
pub struct Loaded<P, C> {
    pub(super) link: fn() -> ExprNode,
    pub(super) select: fn() -> Query<Vec<C>>,
    pub(super) limit: Option<u64>,
    pub(super) place: fn(&mut P, Vec<C>) -> Result<(), ResultError>,
}

impl<P, C> Loaded<P, C> {
    /// The field linked by the `on` condition `link` returns (the child as
    /// source 1, the parent as source 0), whose children `select` reads,
    /// at most `limit` of them per parent, given to a parent by `place`.
    pub const fn new(
        link: fn() -> ExprNode,
        select: fn() -> Query<Vec<C>>,
        limit: Option<u64>,
        place: fn(&mut P, Vec<C>) -> Result<(), ResultError>,
    ) -> Self {
        Self {
            link,
            select,
            limit,
            place,
        }
    }
}

impl<P, C> LoadField<P> for Loaded<P, C>
where
    P: 'static,
    C: Part + Send,
{
    fn link(&self) -> Vec<(&'static str, &'static str)> {
        let mut pairs = Vec::new();

        link_pairs(&(self.link)(), &mut pairs);

        pairs
    }

    fn children(&self) -> Select {
        child_select((self.select)()).0
    }

    fn begin(&'static self, keys: Keys<'_>) -> Result<Option<Box<dyn Level<P>>>, ResultError> {
        let level = field::Field::begin(self, keys)?;

        Ok(level.map(|level| Box::new(level) as Box<dyn Level<P>>))
    }
}
