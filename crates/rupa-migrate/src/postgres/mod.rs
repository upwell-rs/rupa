//! PostgreSQL-only schema features (feature `postgres`): extensions and the
//! operator classes they provide.
//!
//! The portable [`Plan`](crate::Plan) knows nothing about these. Extensions
//! are created by native plan steps that [`PgPlanExt`] builds, which every
//! other engine refuses before anything executes; the classes plug into the
//! dialect-neutral mechanism of [`schema`](crate::schema) (`OpClass`,
//! `IndexableWith`). rupa never installs an extension implicitly. The
//! PostgreSQL drivers re-export this module's items.

mod classes;
mod extension;

pub use classes::{BtreeGist, JsonbPathOps, TrgmOps};
pub use extension::{Extension, InvalidExtension, PgPlanExt};

#[cfg(test)]
mod tests;
