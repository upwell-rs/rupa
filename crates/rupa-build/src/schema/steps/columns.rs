//! Columns and their types, and the types the steps create.

use rupa_migrate::__core::SqlType;
use rupa_migrate::__core::custom::{CompositeField, CustomType};
use rupa_migrate::schema::{ColumnDef, ColumnDefault, ColumnType};
use rupa_schema_syntax::{self as syntax, Column, CreateType, Created, Known, Written};
use syn::Ident;

use super::names::{Unknown, list, text, type_name};
use crate::schema::UnknownPart;

/// The types created by the steps so far, by the name of their Rust type.
#[derive(Default)]
pub(super) struct Types<'a>(Vec<(&'a Ident, &'static CustomType)>);

impl<'a> Types<'a> {
    /// The type `created` declares, which later columns can have.
    pub(super) fn create(
        &mut self,
        created: &'a CreateType,
    ) -> Result<&'static CustomType, Unknown> {
        let name = type_name(&created.name);
        let ty = match &created.created {
            Created::Enum(labels) => {
                let (labels, bits): (Vec<&'static str>, Vec<i64>) = labels
                    .iter()
                    .map(|(label, bit)| (&*label.clone().leak(), *bit))
                    .unzip();

                CustomType::enumeration(list(labels))
                    .with_bits(list(bits))
                    .named(name)
            }
            Created::Composite(fields) => {
                let fields = fields
                    .iter()
                    .map(|(name, ty)| {
                        let (sql, column) = self.types(ty)?;

                        Ok(CompositeField::new(name.clone().leak(), sql, column))
                    })
                    .collect::<Result<_, _>>()?;

                CustomType::composite(name, list(fields))
            }
            _ => return Err(Unknown(UnknownPart::TypeKind)),
        };
        let ty = leaked(ty);

        self.0.push((&created.item.ident, ty));

        Ok(ty)
    }

    /// `column`, without its keys.
    pub(super) fn def(&self, column: &Column) -> Result<ColumnDef, Unknown> {
        let mut def = ColumnDef::new(text(&column.name), self.column_type(&column.ty)?);

        if column.ty.nullable {
            def = def.nullable();
        }

        if column.key.as_ref().is_some_and(|key| key.generated) {
            def = def.identity();
        }

        if let Some(default) = &column.default {
            def = def.default(match default {
                syntax::ColumnDefault::Sql(sql) => ColumnDefault::Sql(text(sql)),
                syntax::ColumnDefault::Now(_) => ColumnDefault::Now,
                syntax::ColumnDefault::Verbatim(sql) => ColumnDefault::Verbatim(text(sql)),
                _ => return Err(Unknown(UnknownPart::ColumnDefault)),
            });
        }

        if let Some(comment) = &column.comment {
            def = def.comment(text(comment));
        }

        Ok(def)
    }

    /// The type of a column or field written as `ty`.
    pub(super) fn column_type(
        &self,
        ty: &rupa_schema_syntax::ColumnType,
    ) -> Result<ColumnType, Unknown> {
        self.types(ty).map(|(_, column)| column)
    }

    fn types(&self, ty: &rupa_schema_syntax::ColumnType) -> Result<(SqlType, ColumnType), Unknown> {
        match &ty.written {
            Written::Rust { known, .. } => self.known(known),
            Written::Json(_) => Ok(of(SqlType::Json)),
            Written::Named(name) => Ok(custom(CustomType::by_name(type_name(name)))),
            Written::Set(name) => {
                let of = leaked(CustomType::by_name(type_name(name)));

                Ok(custom(CustomType::set(of)))
            }
            _ => Err(Unknown(UnknownPart::ColumnType)),
        }
    }

    /// What `ScalarColumn` says of the Rust type `known`.
    fn known(&self, known: &Known) -> Result<(SqlType, ColumnType), Unknown> {
        Ok(match known {
            Known::Bool => of(SqlType::Bool),
            Known::I16 => of(SqlType::I16),
            Known::I32 => of(SqlType::I32),
            Known::I64 => of(SqlType::I64),
            Known::F32 => of(SqlType::F32),
            Known::F64 => of(SqlType::F64),
            Known::Text => of(SqlType::Text),
            Known::VarChar(length) => (SqlType::Text, ColumnType::VarChar(*length)),
            Known::Bytes => of(SqlType::Bytes),
            Known::VarBinary(length) => (SqlType::Bytes, ColumnType::VarBinary(*length)),
            Known::Binary(length) => (SqlType::Bytes, ColumnType::Binary(*length)),
            Known::Decimal {
                precision, scale, ..
            } => (
                SqlType::Decimal,
                ColumnType::Decimal {
                    precision: *precision,
                    scale: *scale,
                },
            ),
            Known::Uuid => of(SqlType::Uuid),
            Known::Date => of(SqlType::Date),
            Known::Time => of(SqlType::Time),
            Known::Timestamp => of(SqlType::Timestamp),
            Known::TimestampTz => of(SqlType::TimestampTz),
            Known::Json => of(SqlType::Json),
            Known::Array(element) => {
                let (sql, column) = self.known(element)?;

                custom(CustomType::array(sql, column))
            }
            Known::EnumSet(ident) => custom(CustomType::set(self.created(ident)?)),
            Known::Created(ident) => of(SqlType::Custom(self.created(ident)?)),
            _ => return Err(Unknown(UnknownPart::ColumnType)),
        })
    }

    fn created(&self, ident: &Ident) -> Result<&'static CustomType, Unknown> {
        self.0
            .iter()
            .rev()
            .find(|(own, _)| *own == ident)
            .map(|(_, ty)| *ty)
            .ok_or(Unknown(UnknownPart::CreatedType))
    }
}

/// The type of a value and of the column that holds it.
const fn of(sql: SqlType) -> (SqlType, ColumnType) {
    (sql, ColumnType::from_sql(sql))
}

fn custom(ty: CustomType) -> (SqlType, ColumnType) {
    of(SqlType::Custom(leaked(ty)))
}

/// `ty`, borrowed for the whole program as [`text`] is.
fn leaked(ty: CustomType) -> &'static CustomType {
    Box::leak(Box::new(ty))
}
