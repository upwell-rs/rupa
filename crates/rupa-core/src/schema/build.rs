//! Builders for schema definitions, from literals or from entities.

use super::{
    Check, ColumnDef, ColumnDefault, ColumnType, Constraint, ForeignKey, ReferentialAction, Table,
    Unique,
};
use crate::column::{Column, ColumnMeta, Generated, Reference};
use crate::custom::{CustomKind, str_eq};
use crate::entity::Relation;
use crate::ir::TableRef;
use crate::value::ScalarColumn;

impl ColumnDef {
    /// A `NOT NULL` column of type `ty`.
    pub const fn new(name: &'static str, ty: ColumnType) -> Self {
        Self {
            name,
            ty,
            nullable: false,
            generated: None,
            default: None,
            unique: false,
            comment: None,
        }
    }

    /// The column an entity field handle describes: its name, its type
    /// (with the length of a `VarChar<N>` field) and its nullability.
    pub const fn of<E, T, K>(column: Column<E, T, K>) -> Self {
        let mut def = Self::new(column.name(), column.column_type());

        def.nullable = column.nullable();

        def
    }

    /// A column named `name` that stores `T`: its type (`VarChar<256>` is
    /// `VARCHAR(256)`) and its nullability (`Option<T>` admits `NULL`).
    pub const fn typed<T: ScalarColumn>(name: &'static str) -> Self {
        let mut def = Self::new(name, T::COLUMN_TYPE);

        def.nullable = T::NULLABLE;

        def
    }

    /// The column an entity's metadata describes, including generation.
    pub const fn from_meta(meta: &ColumnMeta) -> Self {
        let mut def = Self::new(meta.name, meta.column_type);

        def.nullable = meta.nullable;
        def.generated = meta.generated;

        def
    }

    /// Admits `NULL`.
    pub const fn nullable(mut self) -> Self {
        self.nullable = true;

        self
    }

    /// Rejects `NULL`.
    pub const fn not_null(mut self) -> Self {
        self.nullable = false;

        self
    }

    /// Replaces the type, e.g. `Text` by `VarChar(255)` for an indexed column.
    pub const fn ty(mut self, ty: ColumnType) -> Self {
        self.ty = ty;

        self
    }

    /// An integer identity (auto-increment) column.
    pub const fn identity(mut self) -> Self {
        self.generated = Some(Generated::Identity);

        self
    }

    /// Sets the default value.
    pub fn default(mut self, default: ColumnDefault) -> Self {
        self.default = Some(default);

        self
    }

    /// Adds a single-column `UNIQUE` constraint.
    pub const fn unique(mut self) -> Self {
        self.unique = true;

        self
    }

    /// Sets the column's comment, plain text the database stores with it.
    /// PostgreSQL and MySQL store it; SQLite has no comments and ignores it.
    /// Text with a NUL is refused on every dialect, and text with a
    /// backslash on MySQL, when the definition is rendered.
    ///
    /// On an existing column, [`SchemaOp::CommentColumn`](super::SchemaOp::CommentColumn)
    /// sets it. MySQL can change a column's comment only by restating the
    /// column (`MODIFY COLUMN`), so this definition must match the existing
    /// column there:
    ///
    /// - the type, nullability, default and identity are restated, and one
    ///   that differs from the existing column's is **applied** with the
    ///   comment, converting the stored values if the type changed;
    /// - what a `ColumnDef` cannot express, such as a collation or
    ///   `ON UPDATE CURRENT_TIMESTAMP`, is **lost**;
    /// - `UNIQUE` and the length check of a `Binary(N)` column are left out
    ///   of the restatement and stay as they are, since MySQL would add each
    ///   a second time.
    ///
    /// Write the `ALTER TABLE` as native SQL for a column that needs more.
    pub const fn comment(mut self, comment: &'static str) -> Self {
        self.comment = Some(comment);

        self
    }
}

/// A column named `name` that stores `T`: [`ColumnDef::typed`].
pub const fn column<T: ScalarColumn>(name: &'static str) -> ColumnDef {
    ColumnDef::typed::<T>(name)
}

impl ColumnType {
    /// [`From<SqlType>`], usable in constants.
    ///
    /// [`SqlType::Decimal`](crate::value::SqlType::Decimal) carries no
    /// precision, so it becomes `Decimal { precision: 0, scale: 0 }`, which
    /// DDL refuses at preflight as an undeclared decimal
    /// (`SchemaError::UndeclaredDecimal`): only `Decimal<P, S>` declares a
    /// decimal column.
    pub const fn from_sql(ty: crate::value::SqlType) -> Self {
        use crate::value::SqlType;

        match ty {
            SqlType::Bool => Self::Bool,
            SqlType::I16 => Self::SmallInt,
            SqlType::I32 => Self::Int,
            SqlType::I64 => Self::BigInt,
            SqlType::F32 => Self::Real,
            SqlType::F64 => Self::Double,
            SqlType::Text => Self::Text,
            SqlType::Bytes => Self::Bytes,
            SqlType::Uuid => Self::Uuid,
            SqlType::Date => Self::Date,
            SqlType::Time => Self::Time,
            SqlType::Timestamp => Self::Timestamp,
            SqlType::TimestampTz => Self::TimestampTz,
            SqlType::Json => Self::Json,
            SqlType::Decimal => Self::Decimal {
                precision: 0,
                scale: 0,
            },
            SqlType::Custom(ty) => Self::Custom(ty),
        }
    }

    /// `self == other`, usable in constants: such as whether an alias names
    /// the type it looks like.
    pub const fn same(self, other: Self) -> bool {
        match (self, other) {
            (Self::VarChar(n), Self::VarChar(other))
            | (Self::VarBinary(n), Self::VarBinary(other))
            | (Self::Binary(n), Self::Binary(other)) => n == other,
            (
                Self::Decimal { precision, scale },
                Self::Decimal {
                    precision: digits,
                    scale: decimals,
                },
            ) => precision == digits && scale == decimals,
            (Self::Kind(spec), Self::Kind(other)) => str_eq(spec.name, other.name),
            (Self::Custom(ty), Self::Custom(other)) => match (ty.kind, other.kind) {
                (CustomKind::Array { column, .. }, CustomKind::Array { column: other, .. }) => {
                    column.same(other)
                }
                _ => ty.same(other),
            },
            (Self::Bool, Self::Bool)
            | (Self::SmallInt, Self::SmallInt)
            | (Self::Int, Self::Int)
            | (Self::BigInt, Self::BigInt)
            | (Self::Real, Self::Real)
            | (Self::Double, Self::Double)
            | (Self::Text, Self::Text)
            | (Self::Bytes, Self::Bytes)
            | (Self::Uuid, Self::Uuid)
            | (Self::Date, Self::Date)
            | (Self::Time, Self::Time)
            | (Self::Timestamp, Self::Timestamp)
            | (Self::TimestampTz, Self::TimestampTz)
            | (Self::Json, Self::Json) => true,
            _ => false,
        }
    }
}

impl Table {
    /// An empty table in the default schema.
    pub fn named(name: &'static str) -> Self {
        Self::at(TableRef::new(name))
    }

    /// An empty table at `table`.
    pub fn at(table: TableRef) -> Self {
        Self {
            table,
            columns: Vec::new(),
            primary_key: Vec::new(),
            foreign_keys: Vec::new(),
            constraints: Vec::new(),
            comment: None,
        }
    }

    /// The table entity `E` describes: its columns, primary key, identity
    /// and foreign keys, as they are when the plan is built.
    ///
    /// The definition follows `E`: if `E` changes later, so does every plan
    /// built from it, and an applied migration's checksum stops matching.
    /// Declare frozen tables with [`Table::named`] or a migration-local entity.
    pub fn of<E: Relation>() -> Self {
        let mut table = Self::at(E::TABLE);

        for meta in E::COLUMNS {
            table.columns.push(ColumnDef::from_meta(meta));

            if meta.primary_key {
                table.primary_key.push(meta.name);
            }

            if let Some(references) = meta.references {
                table
                    .foreign_keys
                    .push(ForeignKey::new([meta.name], references));
            }
        }

        for key in E::KEY_REFERENCES {
            table
                .foreign_keys
                .push(ForeignKey::new(key.columns.iter().copied(), key.references));
        }

        table
    }

    /// Adds `column`, or replaces the column of the same name.
    pub fn column(mut self, column: ColumnDef) -> Self {
        match self.columns.iter_mut().find(|c| c.name == column.name) {
            Some(existing) => *existing = column,
            None => self.columns.push(column),
        }

        self
    }

    /// Removes the column `name`, with its primary key, foreign key and
    /// `UNIQUE` constraint parts. A check stays; one that still names the
    /// column is refused when the table is rendered.
    pub fn without(mut self, name: &str) -> Self {
        self.columns.retain(|c| c.name != name);
        self.primary_key.retain(|c| *c != name);
        self.foreign_keys.retain(|f| !f.columns.contains(&name));
        self.constraints.retain(|c| match c {
            Constraint::Unique(unique) => unique.columns.iter().all(|column| column.name != name),
            Constraint::Check(_) => true,
        });

        self
    }

    /// Sets the primary key columns.
    pub fn primary_key(mut self, columns: impl IntoIterator<Item = &'static str>) -> Self {
        self.primary_key = columns.into_iter().collect();

        self
    }

    /// Adds `foreign_key`, replacing one over the same columns.
    pub fn foreign_key(mut self, foreign_key: ForeignKey) -> Self {
        self.foreign_keys
            .retain(|f| f.columns != foreign_key.columns);
        self.foreign_keys.push(foreign_key);

        self
    }

    /// Adds `constraint`, replacing one of the same name.
    pub fn constraint(mut self, constraint: impl Into<Constraint>) -> Self {
        let constraint = constraint.into();

        self.constraints.retain(|c| c.name() != constraint.name());
        self.constraints.push(constraint);

        self
    }

    /// Adds a named `CHECK` constraint: [`Check::on`] or [`Check::new`].
    pub fn check(self, check: Check) -> Self {
        self.constraint(check)
    }

    /// Adds a named `UNIQUE` constraint: [`Unique::on`] or [`Unique::new`].
    pub fn unique(self, unique: impl Into<Unique>) -> Self {
        self.constraint(unique.into())
    }

    /// Sets the table's comment, plain text the database stores with it.
    /// PostgreSQL and MySQL store it; SQLite has no comments and ignores it.
    /// Text with a NUL is refused on every dialect, and text with a
    /// backslash on MySQL, when the table is rendered.
    pub fn comment(mut self, comment: &'static str) -> Self {
        self.comment = Some(comment);

        self
    }
}

impl ForeignKey {
    /// `columns` referencing `references`, with no delete action.
    pub fn new(columns: impl IntoIterator<Item = &'static str>, references: Reference) -> Self {
        Self {
            columns: columns.into_iter().collect(),
            references,
            on_delete: ReferentialAction::NoAction,
        }
    }

    /// `columns` referencing the id of entity `E`.
    pub fn to<E: Relation>(columns: impl IntoIterator<Item = &'static str>) -> Self {
        Self::new(
            columns,
            Reference {
                table: E::TABLE,
                columns: E::ID_COLUMNS,
            },
        )
    }

    /// Sets what deleting a referenced row does.
    pub fn on_delete(mut self, action: ReferentialAction) -> Self {
        self.on_delete = action;

        self
    }
}
