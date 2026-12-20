//! Bound parameters and their placeholders.

use rupa_core::Value;
use rupa_core::ir::{Binding, Slot};

use super::Writer;
use crate::RenderError;

impl Writer<'_> {
    pub(super) fn param(&mut self, v: &Value) {
        if let Some(sources) = &mut self.sources {
            sources.push(std::ptr::from_ref(v));
        }

        match &mut self.bindings {
            Some(bindings) => bindings.push(Binding::Value(v.clone())),
            None => self.params.push(v.clone()),
        }

        self.placeholder();
    }

    /// A parameter slot: its value comes with the call. A statement
    /// prepared for many calls binds it; one rendered with its values has
    /// none to bind.
    pub(super) fn slot(&mut self, slot: Slot) -> Result<(), RenderError> {
        let Some(bindings) = &mut self.bindings else {
            return Err(RenderError::UnboundSlot(slot));
        };

        bindings.push(Binding::Slot(slot));
        self.placeholder();

        Ok(())
    }

    /// The next placeholder.
    fn placeholder(&mut self) {
        let count = self.params.len() + self.bindings.as_ref().map_or(0, Vec::len);

        self.syntax.placeholder(count, &mut self.sql);
    }

    /// Binds a value the writer made itself, without copying it. Such
    /// statements bypass the cache, so there are no sources to record.
    pub(super) fn owned_param(&mut self, v: Value) {
        debug_assert!(
            self.sources.is_none(),
            "a statement with writer-made values is never cached"
        );

        match &mut self.bindings {
            Some(bindings) => bindings.push(Binding::Value(v)),
            None => self.params.push(v),
        }

        self.placeholder();
    }
}
