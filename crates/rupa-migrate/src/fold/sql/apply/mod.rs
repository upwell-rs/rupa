//! Running a [`Change`](super::change::Change) through the operations of the
//! schema so far. Nothing here depends on the engine that wrote it.

mod columns;
mod copies;
mod foreign_keys;
mod functions;
mod indexes;
mod keys;
mod mysql_drops;
mod mysql_keys;
mod parts;
mod reach;
mod relations;
mod renames;
mod restated;
mod run;
mod tables;
mod taken;
mod types;
mod whole;
