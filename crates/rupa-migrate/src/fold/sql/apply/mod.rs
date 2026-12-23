//! Running a [`Change`](super::change::Change) through the operations of the
//! schema so far. Nothing here depends on the engine that wrote it.

mod along;
mod columns;
mod copies;
mod drops;
mod foreign_keys;
mod indexes;
mod keys;
mod moves;
mod mysql_drops;
mod mysql_keys;
mod objects;
mod parts;
mod reach;
mod reads;
mod relations;
mod renames;
mod restated;
mod run;
mod schemas;
mod sequences;
mod signatures;
mod sources;
mod tables;
mod taken;
mod triggers;
mod types;
mod users;
mod whole;
