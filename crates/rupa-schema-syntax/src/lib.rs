//! The syntax of `rupa::schema_change!`, read alike by the macro and by
//! `rupa-build`.
//!
//! [`SchemaChange`] is one migration. Its [`Body`]s are flat: each
//! [`Step`] is one operation of the plan it lowers to, in order.
//!
//! The parts it shares with rupa's derives and `table!` are here too:
//! [`Key`] and [`ColumnOption`] for `#[id]` and `#[column(..)]`,
//! [`EnumLabels`] and [`CompositeFields`] for the enums and structs of
//! `#[derive(EnumValue)]` and `#[derive(Composite)]`.
//!
//! ```
//! let file: syn::File = syn::parse_str(
//!     r#"rupa::schema_change! {
//!         CreateTags;
//!
//!         up { create_table "tags" { #[id(generated)] id: i64, label: String } }
//!         down { drop_table "tags"; }
//!     }"#,
//! )?;
//! let change = rupa_schema_syntax::find(&file)?.expect("a migration");
//!
//! assert_eq!(change.ident, "CreateTags");
//! assert_eq!(change.up.steps.len(), 1);
//! assert!(change.down.is_some());
//! # Ok::<(), syn::Error>(())
//! ```

#![warn(missing_docs)]

mod attribute;
mod body;
mod casing;
mod change;
mod column;
mod composite;
mod copied;
mod duplicates;
mod enums;
mod name;
mod step;
mod table;
mod ty;
mod types;

#[cfg(test)]
mod tests;

pub use attribute::{ColumnOption, Key, crate_path, option_inner, text, vec_inner};
pub use body::Body;
pub use change::{SchemaChange, find};
pub use column::{Column, ColumnDefault, OnDelete, References};
pub use composite::{CompositeField, CompositeFields};
pub use copied::{Capability, EntityAttributes, Target, capabilities};
pub use enums::{EnumLabel, EnumLabels};
pub use name::ObjectName;
pub use step::{
    CreateIndex, CreateTable, CreateType, Created, Position, Step, TypeChange, TypeKind,
};
pub use ty::{ColumnType, Known, Written};
