//! The running digest and the primitive records every other encoder writes.

use rupa_core::Dialect;
use rupa_core::ir::TableRef;
use sha2::Sha256;

use crate::catalog::checksum::hash_field;

/// Writes canonical records into a running digest.
///
/// A DSL call is recorded as its lowering for `target`. Without a target
/// the encoder lowers nothing and only notes that it met a DSL call: the
/// digest of such a pass names no dialect, so it is discarded.
pub(in crate::catalog) struct Encoder<'h> {
    hash: &'h mut Sha256,
    pub(super) target: Option<&'h dyn Dialect>,
    pub(super) dsl: bool,
}

impl<'h> Encoder<'h> {
    pub(in crate::catalog) fn new(hash: &'h mut Sha256, target: Option<&'h dyn Dialect>) -> Self {
        Self {
            hash,
            target,
            dsl: false,
        }
    }

    /// Whether the encoded records reached a DSL call.
    pub(in crate::catalog) fn reached_dsl(&self) -> bool {
        self.dsl
    }
}

impl Encoder<'_> {
    pub(super) fn table_ref(&mut self, table: TableRef) {
        self.opt(table.schema);
        self.str(table.name);
    }

    pub(super) fn names(&mut self, names: &[&str]) {
        self.len(names.len());

        for name in names {
            self.str(name);
        }
    }

    pub(super) fn number(&mut self, tag: &str, bytes: &[u8]) {
        self.str(tag);
        hash_field(self.hash, bytes);
    }

    pub(super) fn opt(&mut self, value: Option<&str>) {
        match value {
            Some(value) => {
                self.str("some");
                self.str(value);
            }
            None => self.str("none"),
        }
    }

    pub(super) fn flag(&mut self, flag: bool) {
        self.str(if flag { "true" } else { "false" });
    }

    pub(super) fn len(&mut self, len: usize) {
        hash_field(self.hash, &(len as u64).to_be_bytes());
    }

    pub(super) fn str(&mut self, value: &str) {
        hash_field(self.hash, value.as_bytes());
    }
}
