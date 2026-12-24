//! Token tags. Each tag is followed by its node's fields; lists are prefixed
//! with their length, so the stream is unambiguous.

pub const SELECT: u64 = 1;
pub const EXISTS: u64 = 2;
pub const INSERT: u64 = 3;
pub const UPDATE: u64 = 4;
pub const DELETE: u64 = 5;
pub const RAW: u64 = 6;
pub const SECURITY: u64 = 7;
pub const LOCK: u64 = 8;
pub const COUNT: u64 = 9;
pub const NONE: u64 = 10;
pub const SOME: u64 = 11;
pub const RAW_SQL: u64 = 12;
/// Text made at run time. The text is not a token: such a statement is
/// never looked up or stored.
pub const RAW_RUN_TIME: u64 = 13;
pub const PARAM: u64 = 20;
pub const COLUMN: u64 = 21;
pub const UNARY: u64 = 22;
pub const BINARY: u64 = 23;
pub const IN: u64 = 24;
pub const JSON_PATH: u64 = 25;
pub const CAST: u64 = 26;
pub const RAW_OP: u64 = 27;
pub const CALL: u64 = 28;
pub const DSL: u64 = 29;
pub const KEY: u64 = 30;
pub const INDEX: u64 = 31;
pub const VARCHAR_CAST: u64 = 32;
pub const ROW_COMPARE: u64 = 33;
pub const AGGREGATE: u64 = 34;
pub const ROWS: u64 = 35;
pub const VALUE: u64 = 36;
pub const DISTINCT: u64 = 37;
pub const ROW_IN: u64 = 38;
pub const SLOT: u64 = 39;
/// Starts a join's sources; a single table starts with its schema token
/// (`NONE`/`SOME`) instead, so the two never share a shape.
pub const JOIN: u64 = 40;
pub const CONFLICT: u64 = 50;
pub const CONFLICT_COLUMNS: u64 = 51;
pub const CONFLICT_CONSTRAINT: u64 = 52;
pub const DO_NOTHING: u64 = 53;
pub const DO_UPDATE: u64 = 54;
pub const EXCLUDED: u64 = 55;
pub const SUBQUERY: u64 = 60;
pub const OF_TYPE: u64 = 61;
