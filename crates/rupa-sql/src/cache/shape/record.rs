//! [`Shape`] and what it records: tokens, parameter values, names.

use rupa_core::dialect::{Capability, Dialect};
use rupa_core::ir::{ColumnRef, Slot, TableRef};
use rupa_core::{SqlType, Value};

use crate::cache::tag;

/// Builds the token stream of a statement into a borrowed buffer, cloning
/// its parameter values in token order (a hit binds exactly those).
pub(in crate::cache) struct Shape<'a, 'b> {
    pub(super) tokens: &'b mut Vec<u64>,
    pub(in crate::cache) values: Vec<Value>,
    /// The parameters themselves, when recording a binding plan.
    pub(in crate::cache) refs: Vec<&'a Value>,
    pub(super) recording: bool,
    /// Whether the statement still contains a DSL call.
    pub(in crate::cache) saw_dsl: bool,
    /// Whether raw SQL in the statement holds text made at run time.
    pub(in crate::cache) run_time_text: bool,
}

const CAPABILITIES: [Capability; 7] = [
    Capability::Ilike,
    Capability::JsonPath,
    Capability::JsonContainment,
    Capability::Returning,
    Capability::Savepoints,
    Capability::NativeRls,
    Capability::ReadOnlyTransactions,
];

impl<'a, 'b> Shape<'a, 'b> {
    /// Starts a shape with the dialect: its id picks the SQL syntax, and its
    /// capabilities decide what renders at all.
    pub(in crate::cache) fn new(
        dialect: &dyn Dialect,
        tokens: &'b mut Vec<u64>,
        recording: bool,
    ) -> Self {
        let caps = CAPABILITIES
            .iter()
            .enumerate()
            .filter(|(_, c)| dialect.supports(**c))
            .fold(0u64, |mask, (i, _)| mask | (1 << i));

        tokens.clear();
        tokens.push(dialect.id() as u64);
        tokens.push(caps);

        Self {
            tokens,
            values: Vec::new(),
            refs: Vec::new(),
            recording,
            saw_dsl: false,
            run_time_text: false,
        }
    }

    pub(super) fn push(&mut self, token: u64) {
        self.tokens.push(token);
    }

    pub(super) fn len(&mut self, n: usize) {
        self.push(n as u64);
    }

    /// A static string, by address and length: equal tokens mean the same
    /// string (identical text at two addresses only costs a duplicate entry).
    pub(super) fn text(&mut self, s: &'static str) {
        self.push(s.as_ptr() as u64);
        self.len(s.len());
    }

    /// A bound value. A label or a composite also gives its type, which
    /// decides whether a comparison with it is written with qualified
    /// operators and casts.
    pub(super) fn param(&mut self, v: &'a Value) {
        self.push(tag::PARAM);

        if let Some(ty) = v.custom_type() {
            self.cast_type(SqlType::Custom(ty));
        }

        if self.recording {
            self.refs.push(v);
        } else {
            self.values.push(v.clone());
        }
    }

    /// A slot, which a statement rendered through the cache has no value
    /// for: rendering it fails, and errors aren't cached.
    pub(super) fn slot(&mut self, slot: Slot) {
        self.push(tag::SLOT);
        self.push(u64::from(slot.0));
    }

    pub(super) fn table(&mut self, t: TableRef) {
        match t.schema {
            None => self.push(tag::NONE),
            Some(schema) => {
                self.push(tag::SOME);
                self.text(schema);
            }
        }

        self.text(t.name);
    }

    pub(super) fn column(&mut self, c: ColumnRef) {
        self.push(u64::from(c.source.0) | (u64::from(c.depth) << 16));
        self.text(c.name);
    }

    pub(super) fn columns(&mut self, cols: &[ColumnRef]) {
        self.len(cols.len());
        for c in cols {
            self.column(*c);
        }
    }
}
