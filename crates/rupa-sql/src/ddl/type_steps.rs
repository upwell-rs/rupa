//! The steps that create, change, rename and drop types of one's own.
//!
//! Only PostgreSQL has such types. Elsewhere a composite's step renders as an
//! SQL comment that runs nothing, and an enum's is refused: MySQL and SQLite
//! columns declare an enum's labels themselves.

use rupa_core::DialectId;
use rupa_core::custom::{CompositeField, CustomKind, CustomType};
use rupa_core::schema::{ColumnDef, ColumnType, TypeChange, TypeKind, TypeRef, ValuePosition};

use super::render::Ddl;
use super::{LabelRefusal, SchemaError, literal, types};

/// What a composite's step renders as on a dialect without composite types.
const NOTHING: &str = "/* this dialect has no composite types */";

/// The most bytes of a label PostgreSQL keeps.
const POSTGRES_LABEL: usize = 63;

impl Ddl<'_> {
    /// `CREATE TYPE .. AS ENUM (..)` or `CREATE TYPE .. AS (..)`.
    pub(super) fn create_type(&mut self, ty: &CustomType) -> Result<(), SchemaError> {
        let uncreatable = |what| SchemaError::UncreatableType { what };
        let kind = TypeKind::of(ty).ok_or_else(|| {
            uncreatable(match ty.kind {
                CustomKind::Array { .. } => "an array",
                CustomKind::Set { .. } => "a set",
                _ => "a type this version of rupa-sql does not know",
            })
        })?;
        let name = ty
            .name
            .ok_or_else(|| uncreatable("an enum without a PostgreSQL name"))?
            .into();

        if !self.has_types(name, kind)? {
            return Ok(());
        }

        self.sql.push_str("CREATE TYPE ");
        self.type_ref(name);

        match ty.kind {
            CustomKind::Composite { fields } => self.fields(fields),
            _ => self.labels(name, ty.labels()),
        }
    }

    /// `ALTER TYPE` with one change.
    pub(super) fn alter_type(
        &mut self,
        ty: TypeRef,
        change: &TypeChange,
    ) -> Result<(), SchemaError> {
        if !self.has_types(ty, change.kind())? {
            return Ok(());
        }

        self.sql.push_str("ALTER TYPE ");
        self.type_ref(ty);

        match change {
            TypeChange::AddValue { value, position } => {
                self.sql.push_str(" ADD VALUE ");
                self.label(ty, value)?;

                match position {
                    ValuePosition::Before(other) => {
                        self.sql.push_str(" BEFORE ");
                        self.label(ty, other)?;
                    }
                    ValuePosition::After(other) => {
                        self.sql.push_str(" AFTER ");
                        self.label(ty, other)?;
                    }
                    _ => {}
                }
            }
            TypeChange::RenameValue { from, to } => {
                self.sql.push_str(" RENAME VALUE ");
                self.label(ty, from)?;
                self.sql.push_str(" TO ");
                self.label(ty, to)?;
            }
            TypeChange::AddAttribute { name, ty: field } => {
                self.sql.push_str(" ADD ATTRIBUTE ");
                self.field(name, *field)?;
            }
            TypeChange::RenameAttribute { from, to } => {
                self.sql.push_str(" RENAME ATTRIBUTE ");
                self.ident(from);
                self.sql.push_str(" TO ");
                self.ident(to);
            }
            TypeChange::DropAttribute { name } => {
                self.sql.push_str(" DROP ATTRIBUTE ");
                self.ident(name);
            }
            TypeChange::AlterAttribute { name, ty: field } => {
                let field = types::type_name(&ColumnDef::new(name, *field), self.dialect)?;

                self.sql.push_str(" ALTER ATTRIBUTE ");
                self.ident(name);
                self.sql.push_str(" TYPE ");
                self.sql.push_str(&field);
            }
            _ => return Err(SchemaError::UnknownTypeChange(ty)),
        }

        Ok(())
    }

    /// `ALTER TYPE .. RENAME TO ..`, within the type's schema.
    pub(super) fn rename_type(
        &mut self,
        ty: TypeRef,
        kind: TypeKind,
        to: &str,
    ) -> Result<(), SchemaError> {
        if self.has_types(ty, kind)? {
            self.sql.push_str("ALTER TYPE ");
            self.type_ref(ty);
            self.sql.push_str(" RENAME TO ");
            self.ident(to);
        }

        Ok(())
    }

    /// `DROP TYPE`, without `CASCADE`.
    pub(super) fn drop_type(&mut self, ty: TypeRef, kind: TypeKind) -> Result<(), SchemaError> {
        if self.has_types(ty, kind)? {
            self.sql.push_str("DROP TYPE ");
            self.type_ref(ty);
        }

        Ok(())
    }

    /// Whether the dialect has types of `kind`. A composite's step on one
    /// without renders as a comment that runs nothing; an enum's is refused.
    fn has_types(&mut self, ty: TypeRef, kind: TypeKind) -> Result<bool, SchemaError> {
        match (self.dialect, kind) {
            (DialectId::Postgres, _) => Ok(true),
            (_, TypeKind::Composite) => {
                self.sql.push_str(NOTHING);

                Ok(false)
            }
            (dialect, _) => Err(SchemaError::EnumTypeStep { ty, dialect }),
        }
    }

    /// ` AS ENUM ('a', 'b')`.
    fn labels(&mut self, ty: TypeRef, labels: &[&'static str]) -> Result<(), SchemaError> {
        self.sql.push_str(" AS ENUM (");

        for (i, label) in labels.iter().enumerate() {
            if i > 0 {
                self.sql.push_str(", ");
            }

            self.label(ty, label)?;
        }

        self.sql.push(')');

        Ok(())
    }

    /// ` AS ("a" INTEGER, "b" TEXT)`.
    fn fields(&mut self, fields: &[CompositeField]) -> Result<(), SchemaError> {
        self.sql.push_str(" AS (");

        for (i, field) in fields.iter().enumerate() {
            if i > 0 {
                self.sql.push_str(", ");
            }

            self.field(field.name, field.column_type)?;
        }

        self.sql.push(')');

        Ok(())
    }

    /// A field of a composite: its name and type.
    fn field(&mut self, name: &'static str, ty: ColumnType) -> Result<(), SchemaError> {
        let ty = types::type_name(&ColumnDef::new(name, ty), self.dialect)?;

        self.ident(name);
        self.sql.push(' ');
        self.sql.push_str(&ty);

        Ok(())
    }

    /// `label` of the enum `ty`, as a checked literal.
    fn label(&mut self, ty: TypeRef, label: &'static str) -> Result<(), SchemaError> {
        let refuse = |reason| SchemaError::TypeLabel { ty, label, reason };

        if label.len() > POSTGRES_LABEL {
            return Err(refuse(LabelRefusal::TooLong));
        }

        literal::quoted(label, self.dialect, &mut self.sql)
            .ok_or_else(|| refuse(LabelRefusal::Literal))
    }

    /// The type's name, with its schema if it has one.
    fn type_ref(&mut self, ty: TypeRef) {
        if let Some(schema) = ty.schema {
            self.ident(schema);
            self.sql.push('.');
        }

        self.ident(ty.name);
    }
}
