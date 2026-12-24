//! Running a [`Change`](super::change::Change) through the operations of the
//! schema so far. Nothing here depends on the engine that wrote it.

mod columns;
mod foreign_keys;
mod functions;
mod indexes;
mod keys;
mod parts;
mod reach;
mod relations;
mod renames;
mod run;
mod tables;
mod taken;
mod types;
