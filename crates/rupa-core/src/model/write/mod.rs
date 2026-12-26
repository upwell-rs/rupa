//! Writing models: what `#[derive(Model)]` implements for a model with
//! `insert` or `update`, so that it is written with the rows nested in it,
//! or as a row nested in another model.
//!
//! A model adds the row it holds, and the rows nested in it, to a
//! [`Graph`](crate::exec::graph::Graph), which knows no model type. A
//! [`Write`](crate::exec::Write) runs it: several statements in one
//! transaction, one statement without a transaction of its own.

mod children;
mod joined;
mod keys;
mod links;
mod traits;

pub use children::{
    delete_children, insert_children, insert_new_children, save_children, update_children,
};
pub use joined::{
    check_joined, insert_joined, insert_new_joined, joined_beside, stored_joined, update_joined,
};
pub use keys::{Listed, listed_beside};
pub use links::{
    holds_links, joined_link, joined_link_via, joins_fill, links_overlap, links_supply, list_link,
    list_link_via, null_links,
};
pub use traits::{KeyedModel, NestedInsert, NestedUpdate};
