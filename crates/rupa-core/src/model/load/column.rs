//! The types of a relation's columns.

use crate::column::column_named;
use crate::entity::Relation;
use crate::value::SqlType;

/// The type of `R`'s column `name`.
pub(in crate::model) fn column_type<R: Relation>(name: &str) -> SqlType {
    column_named(R::COLUMNS, name)
        .map(|column| column.sql_type)
        .expect("a declared relation's columns are columns of its tables")
}
