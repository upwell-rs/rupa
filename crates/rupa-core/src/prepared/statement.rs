//! [`StaticQuery`], its renderings and its calls.

use std::fmt;
use std::sync::{Arc, OnceLock};

use crate::dialect::DialectId;
use crate::error::ResultError;
use crate::ir::{Binding, Statement, UnboundSlot};
use crate::query::Query;
use crate::value::ValueRef;

/// The number of dialects a [`StaticQuery`] keeps a rendering for.
const DIALECTS: usize = 4;

/// The rendering slot of `dialect`.
const fn dialect_index(dialect: DialectId) -> usize {
    match dialect {
        DialectId::Postgres => 0,
        DialectId::MySql => 1,
        DialectId::Sqlite => 2,
        DialectId::Memory => 3,
    }
}

/// Identifies a [`StaticQuery`] for as long as the program runs: drivers key
/// their prepared statements by it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct StatementId(usize);

/// A statement rendered for one dialect, to be bound many times: its SQL and
/// what each placeholder binds, in placeholder order.
#[derive(Debug, Clone, PartialEq)]
pub struct Prepared {
    sql: Arc<str>,
    bindings: Box<[Binding]>,
    slots: usize,
    fixed: bool,
}

impl Prepared {
    /// SQL `sql` whose placeholders bind `bindings`, in order. The text is
    /// taken to be made at run time, so it is never reported.
    pub fn new(sql: impl Into<Arc<str>>, bindings: Vec<Binding>) -> Self {
        let slots = bindings
            .iter()
            .filter_map(|binding| match binding {
                Binding::Slot(slot) => Some(slot.index() + 1),
                _ => None,
            })
            .max()
            .unwrap_or(0);

        Self {
            sql: sql.into(),
            bindings: bindings.into_boxed_slice(),
            slots,
            fixed: false,
        }
    }

    /// Marks the text as fixed at compile time but for its placeholders, so
    /// that it may be reported.
    #[doc(hidden)]
    #[must_use]
    pub fn fixed_text(mut self) -> Self {
        self.fixed = true;

        self
    }

    /// The text as far as it may be reported: `None` unless it is
    /// [marked](Self::fixed_text) as fixed, as other text may contain data.
    #[doc(hidden)]
    pub fn reported(&self) -> Option<&str> {
        self.fixed.then_some(&*self.sql)
    }

    /// The SQL, with the dialect's placeholders.
    pub fn sql(&self) -> &Arc<str> {
        &self.sql
    }

    /// What each placeholder binds, in order.
    pub fn bindings(&self) -> &[Binding] {
        &self.bindings
    }

    /// The values to bind for a call with `values`, in placeholder order:
    /// borrowed from `values`, or from the statement for its own values.
    ///
    /// # Errors
    ///
    /// [`UnboundSlot`] if a placeholder binds a slot past `values`.
    pub fn values<'a>(
        &'a self,
        values: &'a [ValueRef<'_>],
    ) -> Result<impl ExactSizeIterator<Item = ValueRef<'a>> + Clone, UnboundSlot> {
        if let Some(error) = self.unbound(values.len()) {
            return Err(error);
        }

        Ok(self.bindings.iter().map(move |binding| match binding {
            Binding::Slot(slot) => values[slot.index()].reborrow(),
            Binding::Value(value) => value.as_value_ref(),
        }))
    }

    /// The first slot a call with `bound` values leaves unbound.
    fn unbound(&self, bound: usize) -> Option<UnboundSlot> {
        if bound >= self.slots {
            return None;
        }

        self.bindings.iter().find_map(|binding| match binding {
            Binding::Slot(slot) if slot.index() >= bound => {
                Some(UnboundSlot { slot: *slot, bound })
            }
            _ => None,
        })
    }
}

/// A query built once, the first time it runs, and rendered once per
/// dialect: what `#[repository]` keeps in a `static` for a method whose
/// statement doesn't depend on its values.
///
/// ```
/// use rupa_core::builder::raw;
/// use rupa_core::prepared::{Placeholder, StaticQuery};
/// use rupa_core::query::Query;
///
/// fn build() -> Query<u64> {
///     raw()
///         .sql("DELETE FROM sessions WHERE user_id = ")
///         .bind_param::<i64, _>(Placeholder::<i64>::new(0))
///         .affected()
/// }
///
/// static END_SESSIONS: StaticQuery<u64> = StaticQuery::new(build);
///
/// assert_eq!(END_SESSIONS.query().statement().slot_count(), 1);
/// ```
pub struct StaticQuery<R> {
    build: fn() -> Query<R>,
    query: OnceLock<Query<R>>,
    prepared: [OnceLock<Prepared>; DIALECTS],
}

impl<R> StaticQuery<R> {
    /// The query `build` makes, built when it first runs.
    pub const fn new(build: fn() -> Query<R>) -> Self {
        Self {
            build,
            query: OnceLock::new(),
            prepared: [const { OnceLock::new() }; DIALECTS],
        }
    }

    /// The query, built now if it wasn't yet.
    pub fn query(&self) -> &Query<R> {
        self.query.get_or_init(self.build)
    }

    /// This query's identity.
    pub fn id(&self) -> StatementId {
        StatementId(std::ptr::from_ref(self).addr())
    }

    /// The query with `values` bound to its slots, for one call.
    pub fn bind<'a>(&'a self, values: &'a [ValueRef<'a>]) -> Bound<'a> {
        Bound {
            statement: self.query().statement(),
            values,
            prepared: &self.prepared,
            id: self.id(),
        }
    }

    /// Its rendering for `dialect`, rendered now with `prepare` if it
    /// wasn't yet.
    pub fn prepared<E>(
        &self,
        dialect: DialectId,
        prepare: impl FnOnce(&Statement) -> Result<Prepared, E>,
    ) -> Result<&Prepared, E> {
        prepared(
            &self.prepared[dialect_index(dialect)],
            self.query().statement(),
            prepare,
        )
    }
}

/// A [`StaticQuery`] of any result: what `rupa::verify!` builds and renders
/// for every dialect, so a statement that can't run fails a test instead of
/// its first call.
pub trait StaticStatement: Sync {
    /// The statement, built now if it wasn't yet.
    ///
    /// # Errors
    ///
    /// Why the query refuses to run, as its first call would fail.
    fn statement(&self) -> Result<&Statement, ResultError>;
}

impl<R> StaticStatement for StaticQuery<R>
where
    Self: Sync,
{
    fn statement(&self) -> Result<&Statement, ResultError> {
        let query = self.query();

        query.ensure_runnable()?;

        Ok(query.statement())
    }
}

impl<R> fmt::Debug for StaticQuery<R> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("StaticQuery")
            .field("result", &std::any::type_name::<R>())
            .field("query", &self.query.get())
            .finish_non_exhaustive()
    }
}

/// A [`StaticQuery`]'s statement with the values of one call: what
/// [`Executor::execute_bound`](crate::sync::Executor::execute_bound) runs.
#[derive(Clone, Copy)]
pub struct Bound<'a> {
    statement: &'a Statement,
    values: &'a [ValueRef<'a>],
    prepared: &'a [OnceLock<Prepared>; DIALECTS],
    id: StatementId,
}

impl<'a> Bound<'a> {
    /// The statement, with slots where the values go.
    pub fn statement(&self) -> &'a Statement {
        self.statement
    }

    /// The call's values, by slot.
    pub fn values(&self) -> &'a [ValueRef<'a>] {
        self.values
    }

    /// The statement's identity: the same for every call of it.
    pub fn id(&self) -> StatementId {
        self.id
    }

    /// The statement's rendering for `dialect`, rendered now with `prepare`
    /// if it wasn't yet.
    pub fn prepared<E>(
        &self,
        dialect: DialectId,
        prepare: impl FnOnce(&Statement) -> Result<Prepared, E>,
    ) -> Result<&'a Prepared, E> {
        prepared(
            &self.prepared[dialect_index(dialect)],
            self.statement,
            prepare,
        )
    }

    /// The statement with the values in place of its slots, for an executor
    /// that doesn't bind them separately.
    ///
    /// # Errors
    ///
    /// [`UnboundSlot`] if the statement has a slot past the values.
    pub fn to_statement(&self) -> Result<Statement, UnboundSlot> {
        self.statement.bind_slots(self.values)
    }
}

impl fmt::Debug for Bound<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("Bound")
            .field("id", &self.id)
            .field("statement", &self.statement)
            .field("values", &self.values)
            .finish_non_exhaustive()
    }
}

/// The rendering in `cell`, rendered from `statement` now if there's none.
/// Two threads may both render it; the first one stored is kept.
fn prepared<'a, E>(
    cell: &'a OnceLock<Prepared>,
    statement: &Statement,
    prepare: impl FnOnce(&Statement) -> Result<Prepared, E>,
) -> Result<&'a Prepared, E> {
    if let Some(prepared) = cell.get() {
        return Ok(prepared);
    }

    let rendered = prepare(statement)?;

    Ok(cell.get_or_init(|| rendered))
}
