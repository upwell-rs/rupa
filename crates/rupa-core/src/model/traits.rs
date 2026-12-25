//! The traits a model implements.

use crate::builder::SelectBuilder;
use crate::entity::{Entity, FromRow, Relation};
use crate::error::ResultError;
use crate::ir::SourceId;
use crate::join::OffsetRow;
use crate::row::Row;

use super::load::LoadField;

use super::plan::{Plan, presence_check, present};

/// What a query reads: an [`Entity`] (every column of its table), or a
/// `#[derive(Model)]` struct. [`select`](crate::select) starts the builder
/// the model names.
#[diagnostic::on_unimplemented(
    message = "`{Self}` is not a model",
    label = "a query reads entities and models",
    note = "derive `Entity` on a table's row type, or `Model` on a struct read from one"
)]
pub trait Model: FromRow {
    /// The builder [`select`](crate::select) starts: a
    /// [`SelectBuilder`] for an entity, a
    /// [`ModelSelect`](super::ModelSelect) for a derived model.
    type Select;

    /// Starts a select of `Self` rows.
    fn select() -> Self::Select;
}

impl<E: Entity> Model for E {
    type Select = SelectBuilder<E>;

    fn select() -> SelectBuilder<E> {
        SelectBuilder::new()
    }
}

/// A table with a typed handle struct: one field per column, as a column
/// of a given source. `#[derive(Entity)]` and `rupa::table!` implement it.
/// Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` has no column handles to read a model from",
    note = "a model's base and its joined tables are `#[derive(Entity)]` types or `rupa::table!` markers"
)]
pub trait Handles: Relation {
    /// The handle struct.
    type Fields: Copy;

    /// The handles of source 0, to decode with.
    const FIELDS: Self::Fields;

    /// The handles of source `source`.
    fn fields(source: SourceId) -> Self::Fields;
}

/// What a model reads in one `SELECT`: an entity, or a derived model with
/// its joins. Sources are numbered from the part's base, `0`: a model's
/// global joins follow, then each joined field's sources in field order.
/// Generated code's; not public API.
#[doc(hidden)]
#[diagnostic::on_unimplemented(
    message = "`{Self}` can't fill a joined field",
    label = "neither an entity nor a model",
    note = "a `#[inner_join]` or `#[left_join]` field holds a `#[derive(Entity)]` or a `#[derive(Model)]` type"
)]
pub trait Part: FromRow + 'static {
    /// The base table.
    type Base: Handles;

    /// The handle struct the builder's closures receive.
    type Fields: Copy;

    /// The tables a `#[query]` on these rows finds by type, in source
    /// order: the base, then each global join (an `Option` for a left
    /// join, [`Aliased`] for one with an alias, which is reached through
    /// it instead).
    type Tables;

    /// The scope of a column of one of the [`Tables`](Self::Tables): the
    /// entity's own for an entity's rows, [`InJoin`](crate::scope::InJoin) for a
    /// model's.
    type Scope;

    /// How many sources the part reads: its base and every join.
    const SOURCES: u16;

    /// How many columns it reads.
    const WIDTH: usize;

    /// The columns by which the part's row refers to each row that writing it
    /// can add through a join, the joined row's first in each pair: a list
    /// that inserts or updates such parts can't fill one of them.
    #[doc(hidden)]
    const JOINED_LINKS: &'static [&'static [(&'static str, &'static str)]] = &[];

    /// How many columns tell that a left-joined part is there: see
    /// [`presence`](Self::presence).
    const PRESENCE: usize;

    /// Evaluated where the part is left-joined, so that a table among its
    /// [`presence`](Self::presence) sources with neither an id nor a `NOT
    /// NULL` column fails to compile: see
    /// [`presence_check`].
    const PRESENT: ();

    /// Its `#[loaded]` fields, in declaration order; none for an entity.
    const LOADS: &'static [&'static dyn LoadField<Self>] = &[];

    /// Whether a query of these rows that loads `#[loaded]` fields runs
    /// its statements in one read-only snapshot, outside a transaction:
    /// `#[model(snapshot = false)]` turns it off, and
    /// [`Query::snapshot`](crate::query::Query::snapshot) overrides it.
    const SNAPSHOT: bool = true;

    /// The handles of the part whose base is source `base`.
    fn fields(base: SourceId) -> Self::Fields;

    /// Adds the joins after the base (whose own join the caller adds) and
    /// the columns. Under a left join (`left`) every join is a left join.
    fn plan(plan: &mut Plan, base: SourceId, left: bool);

    /// Adds the columns that are all non-`NULL` when the part is there:
    /// a key of its base and of each source joined inner within it.
    fn presence(plan: &mut Plan, base: SourceId);

    /// Whether the [`presence`](Self::presence) columns from `at` on are
    /// all non-`NULL`.
    fn present(row: &dyn Row, at: usize) -> Result<bool, ResultError>;

    /// Decodes the part from column `at` on.
    fn read(row: &dyn Row, at: usize) -> Result<Self, ResultError>;
}

impl<E: Entity + Handles> Part for E {
    type Base = E;
    type Fields = E::Fields;
    type Tables = (E,);
    type Scope = E;

    const SOURCES: u16 = 1;
    const WIDTH: usize = E::COLUMNS.len();
    const PRESENCE: usize = 1;
    const PRESENT: () = presence_check::<E>();

    fn fields(base: SourceId) -> E::Fields {
        E::fields(base)
    }

    fn plan(plan: &mut Plan, base: SourceId, _left: bool) {
        plan.columns::<E>(base);
    }

    fn presence(plan: &mut Plan, base: SourceId) {
        plan.presence::<E>(base);
    }

    fn present(row: &dyn Row, at: usize) -> Result<bool, ResultError> {
        present::<E>(row, at)
    }

    fn read(row: &dyn Row, at: usize) -> Result<Self, ResultError> {
        match at {
            0 => E::from_row(row),
            at => E::from_row(&OffsetRow::new(row, at)),
        }
    }
}

/// The place of a global join with an alias among a model's
/// [`Tables`](Part::Tables): never a table found by type, since the alias
/// names it. Generated code's; not public API.
#[doc(hidden)]
#[derive(Debug, Clone, Copy)]
pub struct Aliased;
