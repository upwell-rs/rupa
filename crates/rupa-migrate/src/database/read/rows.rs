//! The rows every engine's catalog queries return, in the order of their
//! columns.

use rupa_core::error::ResultError;
use rupa_core::{FromRow, Row, ScalarColumn};

/// Reads the columns of a row one after the other.
struct Columns<'r> {
    row: &'r dyn Row,
    index: usize,
}

impl Columns<'_> {
    /// The next column.
    fn read<T: ScalarColumn>(&mut self) -> Result<T, ResultError> {
        let value = self.row.get(self.index, T::SQL_TYPE)?;

        self.index += 1;

        Ok(T::from_value(value)?)
    }
}

/// Declares a row whose fields are the query's columns, in order.
macro_rules! row {
    ($(#[$meta:meta])* $name:ident { $($(#[$field_meta:meta])* $field:ident: $ty:ty,)+ }) => {
        $(#[$meta])*
        #[derive(Debug)]
        pub(crate) struct $name { $($(#[$field_meta])* pub(super) $field: $ty,)+ }

        impl FromRow for $name {
            fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
                let mut columns = Columns { row, index: 0 };

                Ok(Self { $($field: columns.read()?,)+ })
            }
        }
    };
}

/// Everything an engine's queries returned. Rows of one owner are in the
/// order the schema lists them.
#[derive(Debug, Default)]
pub(crate) struct Rows {
    pub(crate) namespace: Vec<NamespaceRow>,
    pub(crate) types: Vec<TypeRow>,
    pub(crate) labels: Vec<LabelRow>,
    pub(crate) tables: Vec<TableRow>,
    pub(crate) columns: Vec<ColumnRow>,
    pub(crate) keys: Vec<KeyRow>,
    pub(crate) indexes: Vec<IndexRow>,
    pub(crate) objects: Vec<ObjectRow>,
}

row! {
    /// The namespace the connection selected.
    NamespaceRow {
        name: Option<String>,
    }
}

row! {
    /// A declared type.
    TypeRow {
        schema: Option<String>,
        name: String,
        /// `enum`, `composite` or `domain`.
        kind: String,
        comment: Option<String>,
    }
}

row! {
    /// A label of a declared enum.
    LabelRow {
        schema: Option<String>,
        owner: String,
        label: String,
    }
}

row! {
    /// A table.
    TableRow {
        schema: Option<String>,
        name: String,
        comment: Option<String>,
    }
}

row! {
    /// A column of a table or a declared type.
    ColumnRow {
        /// 1 if the owner is a type, 0 if it is a table.
        of_type: i64,
        schema: Option<String>,
        owner: String,
        name: String,
        declared: String,
        /// 1 if the type is the engine's own, so `declared` says it all.
        builtin: i64,
        /// The schema of [`type_name`](Self::type_name).
        type_schema: Option<String>,
        /// The declared type the column has, or has an array of.
        type_name: Option<String>,
        /// 1 for an array of that type.
        array: i64,
        nullable: i64,
        /// `identity`, `computed` or `default`; nothing for an explicit
        /// `DEFAULT NULL`.
        supplied: Option<String>,
        comment: Option<String>,
    }
}

row! {
    /// One column of a primary, unique or foreign key.
    KeyRow {
        schema: Option<String>,
        owner: String,
        /// `primary`, `unique` or `foreign`.
        kind: String,
        name: Option<String>,
        /// The column's position in the key, from 1.
        position: i64,
        column: String,
        referenced_schema: Option<String>,
        referenced_table: Option<String>,
        referenced_column: Option<String>,
        on_update: Option<String>,
        on_delete: Option<String>,
    }
}

row! {
    /// One part of an index.
    IndexRow {
        schema: Option<String>,
        owner: String,
        name: String,
        unique: i64,
        /// The part's position in the index, from 1.
        position: i64,
        column: Option<String>,
        /// The length of a column prefix.
        prefix: Option<i64>,
        expression: Option<String>,
        predicate: Option<String>,
        /// The whole statement, where the catalog has no parts of it.
        definition: Option<String>,
    }
}

row! {
    /// Something with a name that is neither a table nor a type, once for
    /// each argument it takes, in order.
    ObjectRow {
        /// The name of its [`ObjectKind`](crate::ObjectKind).
        kind: String,
        schema: Option<String>,
        name: String,
        /// Tells two apart that have one name.
        id: i64,
        argument: Option<String>,
        table: Option<String>,
    }
}
