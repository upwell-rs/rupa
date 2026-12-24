//! [`Planned`]: what generating from a crate's own migrations does with a
//! planned Rust migration, whose plan its build script can't run.

/// What generating with [`Migrations::schema`](crate::Migrations::schema)
/// does with a planned Rust migration of the crate, whose plan the crate's
/// build script can't run. One written with `rupa::schema_change!` isn't
/// meant: its steps are read.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash)]
#[non_exhaustive]
pub enum Planned {
    /// Fails the build, naming the migration.
    #[default]
    Refuse,
    /// Leaves its changes out of the generated types, with a
    /// `cargo::warning`.
    Ignore,
}
