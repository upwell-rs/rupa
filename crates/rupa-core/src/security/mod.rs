//! Row-level security, delegated to the database's own policies.
//!
//! Only dialects with native row-level security (`Capability::NativeRls`:
//! Postgres) are supported. Emulating policies by rewriting queries is
//! deliberately not offered: it is hard to make airtight and slow at scale.
//!
//! A [`SecurityContext`] holds the values the database's policies read
//! (`current_setting('app.tenant_id')`) and, optionally, a role to switch to
//! (superusers bypass row-level security, so applications usually do).
//! Each mode's `SecureTransactional::begin_with_security` opens a transaction
//! and applies the context inside it in one step, returning a [`SecureTx`] that carries
//! the context with it: a transaction and its context never travel separately.
//!
//! Settings are transaction-local (`set_config(.., true)`): they end with the
//! transaction, so a pooled connection never leaks one request's context into
//! the next.

#[cfg(feature = "async")]
pub(crate) mod asynchronous;
#[cfg(feature = "sync")]
pub(crate) mod sync;
#[cfg(test)]
mod tests;

use std::collections::BTreeMap;

use crate::dialect::{Capability, Dialect};
use crate::error::TxError;
use crate::exec::Engine;

#[cfg(feature = "async")]
pub use asynchronous::apply_security;

// Build shims: the old names at the old paths, until every dependant uses
// the mode modules. Not public API.
#[cfg(feature = "async")]
#[doc(hidden)]
pub use asynchronous::SecureTransactional as AsyncSecureTransactional;
#[cfg(feature = "sync")]
#[doc(hidden)]
pub use sync::SecureTransactional;

/// Values for the database's row-level security policies.
///
/// ```ignore
/// let ctx = SecurityContext::new().set("tenant_id", "42").set("user_id", "7").role("app_user");
/// // Postgres: set_config('app.tenant_id', '42', true), .., set_config('role', 'app_user', true)
/// ```
///
/// Keys are setting names under a namespace (`app` by default): lowercase
/// letters, digits and `_`, starting with a letter or `_`. Keys, values and
/// the role are all sent as bound parameters.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SecurityContext {
    namespace: String,
    entries: BTreeMap<String, String>,
    role: Option<String>,
}

impl Default for SecurityContext {
    fn default() -> Self {
        Self::new()
    }
}

/// Whether `s` is a valid setting-name segment.
pub fn is_valid_key(s: &str) -> bool {
    let mut chars = s.chars();
    chars
        .next()
        .is_some_and(|c| c.is_ascii_lowercase() || c == '_')
        && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl SecurityContext {
    /// An empty context in the `app` namespace.
    pub fn new() -> Self {
        Self {
            namespace: "app".into(),
            entries: BTreeMap::new(),
            role: None,
        }
    }

    /// The setting namespace (`app` in `app.tenant_id`).
    pub fn namespace(mut self, namespace: impl Into<String>) -> Self {
        self.namespace = namespace.into();
        self
    }

    /// Sets `key` (read by policies as `current_setting('<namespace>.<key>')`).
    pub fn set(mut self, key: impl Into<String>, value: impl Into<String>) -> Self {
        self.entries.insert(key.into(), value.into());
        self
    }

    /// The role to switch to for the transaction (`SET LOCAL ROLE`).
    pub fn role(mut self, role: impl Into<String>) -> Self {
        self.role = Some(role.into());
        self
    }

    /// The value set for `key`.
    pub fn get(&self, key: &str) -> Option<&str> {
        self.entries.get(key).map(String::as_str)
    }

    /// The role the transaction switches to, if any.
    pub fn get_role(&self) -> Option<&str> {
        self.role.as_deref()
    }

    /// `(full setting name, value)` pairs, e.g. `("app.tenant_id", "42")`.
    pub fn settings(&self) -> impl Iterator<Item = (String, &str)> {
        self.entries
            .iter()
            .map(|(k, v)| (format!("{}.{k}", self.namespace), v.as_str()))
    }

    /// The first invalid key or namespace, if any.
    pub fn invalid_key(&self) -> Option<&str> {
        if !is_valid_key(&self.namespace) {
            return Some(&self.namespace);
        }

        self.entries
            .keys()
            .find(|k| !is_valid_key(k))
            .map(String::as_str)
    }

    /// Whether the context sets nothing (applying it is a no-op).
    pub fn is_empty(&self) -> bool {
        self.entries.is_empty() && self.role.is_none()
    }
}

/// A transaction opened with a [`SecurityContext`] applied.
///
/// It is an executor and a transaction like any other (repositories run in
/// it unchanged). Nested transactions are savepoints of the same
/// transaction and see the same context.
#[derive(Debug)]
pub struct SecureTx<T> {
    tx: T,
    context: SecurityContext,
}

impl<T> SecureTx<T> {
    /// The context this transaction runs under.
    pub fn context(&self) -> &SecurityContext {
        &self.context
    }

    /// The transaction, without its context.
    pub fn inner(&self) -> &T {
        &self.tx
    }
}

/// A secured transaction runs queries in its transaction's mode.
impl<T: Engine> Engine for SecureTx<T> {
    type Completion = T::Completion;
}

/// `Ok` if `dialect` enforces row-level security natively.
pub fn check_native_rls(dialect: &dyn Dialect) -> Result<(), TxError> {
    if dialect.supports(Capability::NativeRls) {
        Ok(())
    } else {
        Err(TxError::Unsupported {
            dialect: dialect.id(),
            capability: Capability::NativeRls,
        })
    }
}

impl<T> SecureTx<T> {
    /// Wraps a transaction on which `context` has already been applied.
    /// Prefer `begin_with_security`, which applies it; this is for pools
    /// and adapters that open the transaction themselves.
    pub fn from_parts(tx: T, context: SecurityContext) -> Self {
        Self { tx, context }
    }

    /// The transaction, without its context.
    pub fn into_inner(self) -> T {
        self.tx
    }
}
