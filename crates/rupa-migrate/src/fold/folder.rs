//! [`Folder`]: the schema a sequence of plans leaves behind.

use std::sync::Arc;

#[cfg(feature = "schema")]
use super::sql::Extent;
use super::{Context, FoldError, Mode};
use crate::{DatabaseSchema, Engine, EntityAttributes, Plan};

/// Folds plans, in the order they run, into the schema they leave behind
/// on an engine, as `read_schema` would report it there. Each plan is
/// checked against the plans before it: a step that uses something an
/// earlier step dropped or never made, or makes something that exists, is
/// refused.
///
/// With the `schema` feature the SQL of scripts and steps is read too. A
/// statement whose changes rupa can't read is refused, and so is every SQL or
/// native step without the feature. Views, functions, triggers and whatever
/// else only SQL makes are kept by name, in
/// [`objects`](crate::DatabaseSchema::objects).
///
/// PostgreSQL's `public.users` and SQLite's `main.users` are `users`: the
/// schema is folded as a connection with the default search path sees it. Any
/// other name with a schema and one without are two names, so name each table
/// the same way throughout.
#[derive(Debug, Clone)]
pub struct Folder {
    pub(super) context: Context<Arc<str>>,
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
        self.plan_with(source, plan, &[])
    }

    /// Folds `plan` as [`plan`](Self::plan) does, with what its migration says
    /// of the generated code.
    #[doc(hidden)]
    pub fn plan_with(
        &mut self,
        source: &str,
        plan: &Plan,
        attributes: &[EntityAttributes],
    ) -> Result<(), FoldError> {
        let by: Arc<str> = Arc::from(source);

        self.context
            .plan(&by, plan, attributes)
            .map_err(|error| error.map(|by| by.to_string()))
    }

    /// Folds the SQL script `sql`, which `source` names in errors: a
    /// migration's file. `first_line` is the line of the file that `sql`
    /// starts on, 1 for the whole file. The `--` lines a file starts with are
    /// its header, not the docs of what follows them.
    ///
    /// # Errors
    ///
    /// The statement that can't follow the ones before it, or that rupa can't
    /// read. The schema keeps the statements before it.
    #[cfg(feature = "schema")]
    pub fn script(&mut self, source: &str, first_line: u32, sql: &str) -> Result<(), FoldError> {
        let by: Arc<str> = Arc::from(source);
        let extent = if first_line > 1 {
            Extent::Part
        } else {
            Extent::File
        };

        self.context.script(&by, sql, extent).map_err(|mut error| {
            if let Some(statement) = &mut error.statement {
                statement.line = statement.line.saturating_add(first_line.saturating_sub(1));
            }

            error.map(|by| by.to_string())
        })
    }

    /// The schema the plans leave behind.
    pub fn finish(self) -> DatabaseSchema {
        self.context.finish()
    }
}
