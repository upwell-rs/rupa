//! Models: what a query reads.
//!
//! An [`Entity`](crate::Entity) is a table you work with; a [`Model`] is
//! what you read. Every entity is the trivial model (all its own columns),
//! so `select::<User>()` starts a [`SelectBuilder`](crate::builder::SelectBuilder).
//! A `#[derive(Model)]` struct reads columns of its base table, columns of
//! tables joined for it, and whole entities or nested models joined to
//! one of its fields, in one `SELECT`; `select::<Summary>()` starts a
//! [`ModelSelect`].
//!
//! ```ignore
//! #[derive(Model)]
//! #[model(entity = Order, left_join = Coupon)]
//! struct OrderSummary {
//!     id: i64,                                       // Order's `id` column
//!     #[from(Coupon::code)] coupon: Option<String>,  // a column of the global join
//!     #[inner_join] customer: CustomerBrief,         // a nested model, by the declared relation
//!     #[left_join(via = Order::reviewer)] reviewer: Option<User>,
//! }
//!
//! let rows = select::<OrderSummary>()
//!     .filter(|o| o.customer.name.eq("Ada"))
//!     .order_by(|o| o.id.desc())
//!     .all()
//!     .execute(&db)?;
//! ```
//!
//! Each model has a hidden handle struct with one field per column field,
//! joined field and aliased join, which the builder's closures receive.

mod aggregate;
mod column;
#[cfg(any(feature = "sync", feature = "async"))]
mod keyed;
mod load;
mod plan;
mod query;
mod select;
#[cfg(test)]
mod tests;
mod traits;
mod write;

pub use aggregate::ModelAggregate;
#[doc(hidden)]
pub use aggregate::aggregate_field;
pub use column::ModelColumn;
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) use keyed::KeyedRows;
pub use load::LoadError;
#[cfg(any(feature = "sync", feature = "async"))]
pub(crate) use load::read_link;
#[doc(hidden)]
pub use load::{BatchLoads, Keys, Level, LoadField, Loaded, link, link_via, one_child};
pub(crate) use load::{Chain, Hook, Key, StreamLoads, chunk_len, one_of, params, same_key};
#[doc(hidden)]
pub use plan::{Plan, from_source, join_on, onto, onto_via, presence_check, present};
#[doc(hidden)]
pub use query::{GroupsHaving, QueryFilter, QueryHaving, Reach, RowField};
pub use select::ModelSelect;
pub use traits::Model;
#[doc(hidden)]
pub use traits::{Aliased, Handles, Part};
#[doc(hidden)]
pub use write::{
    KeyedModel, Listed, NestedInsert, NestedUpdate, check_joined, delete_children, holds_links,
    insert_children, insert_joined, insert_new_children, insert_new_joined, joined_beside,
    joined_link, joined_link_via, joins_fill, links_overlap, links_supply, list_link,
    list_link_via, listed_beside, null_links, save_children, stored_joined, update_children,
    update_joined,
};
