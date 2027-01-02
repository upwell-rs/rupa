//! Repository methods that write a value: what `#[repository]` generates for
//! them, and what runs it.

mod method;
mod run;
mod written;

pub use method::{
    InsertQuery, begin, insert_every, insert_once, insert_one, insert_query, listed, update_one,
};
pub use run::Run;
pub use written::{Affected, ManyIds, OneId, Returned};
