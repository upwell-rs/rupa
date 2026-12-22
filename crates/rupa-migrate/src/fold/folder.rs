//! [`Folder`]: the schema a sequence of plans leaves behind.

use std::sync::Arc;

use super::{Context, FoldError, Mode};
use crate::{DatabaseSchema, Engine, Plan};

/// Folds plans, in the order they run, into the schema they leave behind
/// on an engine, as `read_schema` would report it there. Each plan is
/// checked against the plans before it: a step that uses something an
/// earlier step dropped or never made, or makes something that exists, is
/// refused.
///
/// A SQL or native step is refused, since rupa can't read what it changes.
///
/// A name with a schema and one without are two names: `users` and
/// `public.users` are one table only if the search path says so, which the
/// plans don't tell. Plans that make a table, type or index under one and
/// use it under the other are refused at the first such use, so name each
/// the same way throughout.
#[derive(Debug)]
pub struct Folder {
    context: Context<Arc<str>>,
}

impl Folder {
    /// An empty schema of `engine`.
    pub const fn new(engine: Engine) -> Self {
        Self {
            context: Context::new(engine, Mode::Fold),
        }
    }

    /// Folds `plan`, which `source` names in errors: a migration's version
    /// or file.
    ///
    /// # Errors
    ///
    /// The step that can't follow the plans before it, with why. The schema
    /// keeps the steps before it.
    pub fn plan(&mut self, source: &str, plan: &Plan) -> Result<(), FoldError> {
        let by: Arc<str> = Arc::from(source);

        self.context.plan(&by, plan).map_err(|error| FoldError {
            migration: error.migration.to_string(),
            step: error.step,
            kind: Box::new((*error.kind).map(|by| by.to_string())),
        })
    }

    /// The schema the plans leave behind.
    pub fn finish(self) -> DatabaseSchema {
        self.context.finish()
    }
}
