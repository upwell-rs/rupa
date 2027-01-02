//! Repository methods that write a value: what `#[repository]` generates for
//! them, and what runs it.

mod method;
mod run;
mod written;

pub use method::{
    InsertQuery, begin, insert_once, insert_query, insert_values, listed, update_values,
};
pub use run::Run;
pub use written::{Affected, Ids, Returned};
