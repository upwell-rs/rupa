//! The enums and composites of a schema, and the Rust type of every column
//! and attribute: a scalar, an array, a generated or the application's
//! enum, a set of one, a composite, or a domain's base type.

use std::borrow::Cow;
use std::collections::HashMap;
use std::collections::hash_map::Entry;
use std::ptr;

use rupa_migrate::schema::ColumnType;
use rupa_migrate::{
    DatabaseColumn, DatabaseColumnType, DatabaseSchema, DatabaseType, DatabaseTypeKind,
};

use super::declared::Declared;
use super::kept::Kept;
use super::model::{CompositeItem, EnumItem, EnumKind, Item};
use super::overrides::{Override, Overrides};
use super::resolve::{qualified, type_key};
use super::said::Said;
use super::text::Site;
use super::warning::Warning;
use super::{Named, SchemaError, SchemaOptions, composites, enums, rust_type, text};

/// What a column's type is made for.
#[derive(Debug, Clone, Copy)]
enum Target {
    Enum(usize),
    Composite(usize),
}

/// The enums and composites of a schema, the types options set, and what the
/// migrations say of the generated code.
pub(super) struct Types<'a> {
    pub(super) enums: Vec<EnumItem<'a>>,
    pub(super) composites: Vec<CompositeItem<'a>>,
    pub(super) said: &'a Said,
    schema: &'a DatabaseSchema,
    overrides: Overrides<'a>,
}

/// The enums and composites of `schema` with `options`, each with the
/// columns and attributes of its type.
pub(super) fn build<'a>(
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
    kept: &Kept<'a>,
    declared: &'a Declared,
    warnings: &mut Vec<Warning>,
) -> Result<Types<'a>, SchemaError> {
    let overrides = Overrides::new(options)?;
    let mut types = Types {
        enums: enums::resolve(schema, options, kept, &overrides, declared, warnings)?,
        composites: composites::named(schema, options, declared.said())?,
        said: declared.said(),
        schema,
        overrides,
    };
    let fields = composites::fields(&types, options)?;

    for (composite, fields) in types.composites.iter_mut().zip(fields) {
        composite.fields = fields;
    }

    types.find_users(kept);
    types.find_alike();

    Ok(types)
}

impl<'a> Types<'a> {
    /// The field type of `column` of the table `label`, and whether it is a
    /// JSON column of a type the options set: from `given`, the options'
    /// database types, or the type table, in that order.
    ///
    /// A database type's Rust type is cloned because every column of that
    /// type gets it.
    pub(super) fn column_type(
        &self,
        label: &str,
        column: &DatabaseColumn,
        given: Option<&str>,
    ) -> Result<(String, bool), SchemaError> {
        let json = column.ty == DatabaseColumnType::Known(ColumnType::Json);

        match self.overrides.of(given, &column.declared) {
            Some(Override::Given(ty)) => {
                let site = Site::column("ColumnOptions::ty", label, &column.name);

                Ok((text::rust_type(site, ty)?, json))
            }
            Some(Override::DatabaseType(ty)) => Ok((ty.to_owned(), json)),
            None => self
                .rust(Some((label, &column.name)), &column.ty)
                .map(|ty| (ty, false))
                .ok_or_else(|| SchemaError::UnmappedType {
                    table: label.to_owned(),
                    column: column.name.clone(),
                    declared: column.declared.clone(),
                }),
        }
    }

    /// The type of `attribute` of the composite type `ty`, without its
    /// `Option`.
    pub(super) fn attribute_type(
        &self,
        ty: &str,
        attribute: &DatabaseColumn,
    ) -> Result<String, SchemaError> {
        if let Some(Override::DatabaseType(rust)) = self.overrides.of(None, &attribute.declared) {
            return Ok(rust.to_owned());
        }

        self.rust(None, &attribute.ty)
            .ok_or_else(|| SchemaError::UnmappedAttribute {
                ty: ty.to_owned(),
                attribute: attribute.name.clone(),
                declared: attribute.declared.clone(),
            })
    }

    /// The base of the domain `ty` is, or is an array of.
    pub(super) fn domain(&self, ty: &DatabaseColumnType) -> Option<&'a DatabaseColumn> {
        match ty {
            DatabaseColumnType::Array(element) => self.domain(element),
            DatabaseColumnType::Named { schema, name } => {
                match &self.declared(schema.as_deref(), name)?.kind {
                    DatabaseTypeKind::Domain(base) => Some(base.as_ref()),
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// Refuses two types of the generated module with one name: entities,
    /// enums and composites.
    pub(super) fn check_names(&self, items: &[Item<'_>]) -> Result<(), SchemaError> {
        let tables = items.iter().map(|item| {
            (
                &item.name,
                qualified(item.table.schema.as_deref(), &item.table.name),
                "TableOptions::name",
            )
        });
        let enums = self
            .enums
            .iter()
            .filter(|item| item.kind == EnumKind::Generated)
            .map(|item| (&item.name, item.key(), "SchemaOptions::enumeration"));
        let composites = self
            .composites
            .iter()
            .map(|item| (&item.name, type_key(item.ty), "CompositeOptions::name"));
        let mut taken: HashMap<&str, Cow<'_, str>> = HashMap::new();

        for (rust, source, option) in tables.chain(enums).chain(composites) {
            match taken.entry(rust) {
                Entry::Occupied(first) => {
                    return Err(SchemaError::Collision {
                        what: Named::Type,
                        rust: rust.clone(),
                        first: first.remove().into_owned(),
                        second: source.into_owned(),
                        option,
                    });
                }
                Entry::Vacant(entry) => {
                    entry.insert(source);
                }
            }
        }

        Ok(())
    }

    /// The Rust type of `ty`, of the column `place` if it is a column's.
    fn rust(&self, place: Option<(&str, &str)>, ty: &DatabaseColumnType) -> Option<String> {
        match ty {
            DatabaseColumnType::Known(ty) => rust_type::known(*ty),
            DatabaseColumnType::Array(element) => match element.as_ref() {
                DatabaseColumnType::Array(_) => None,
                element => self
                    .rust(place, element)
                    .map(|rust| format!("::std::vec::Vec<{rust}>")),
            },
            DatabaseColumnType::Set(_) => match self.target(place, ty)? {
                Target::Enum(at) => Some(format!("::enumset::EnumSet<{}>", self.enums[at].name)),
                Target::Composite(_) => None,
            },
            _ => match self.domain(ty) {
                Some(base) => self.rust(None, &base.ty),
                None => Some(match self.target(place, ty)? {
                    Target::Enum(at) => self.enums[at].name.clone(),
                    Target::Composite(at) => self.composites[at].name.clone(),
                }),
            },
        }
    }

    /// The enum or composite `ty` is, or is an array or a domain of.
    fn target(&self, place: Option<(&str, &str)>, ty: &DatabaseColumnType) -> Option<Target> {
        match ty {
            DatabaseColumnType::Array(element) => self.target(place, element),
            DatabaseColumnType::Named { schema, name } => {
                let declared = self.declared(schema.as_deref(), name)?;

                match &declared.kind {
                    DatabaseTypeKind::Enum(_) => self
                        .enums
                        .iter()
                        .position(|item| item.ty.is_some_and(|ty| ptr::eq(ty, declared)))
                        .map(Target::Enum),
                    DatabaseTypeKind::Composite(_) => self
                        .composites
                        .iter()
                        .position(|item| ptr::eq(item.ty, declared))
                        .map(Target::Composite),
                    DatabaseTypeKind::Domain(base) => self.target(None, &base.ty),
                    _ => None,
                }
            }
            DatabaseColumnType::Enum(_) | DatabaseColumnType::Set(_) => {
                let (table, column) = place?;
                let key = format!("{table}.{column}");

                self.enums
                    .iter()
                    .position(|item| item.columns.contains(&key))
                    .map(Target::Enum)
            }
            _ => None,
        }
    }

    fn declared(&self, schema: Option<&str>, name: &str) -> Option<&'a DatabaseType> {
        self.schema
            .types
            .iter()
            .find(|ty| ty.schema.as_deref() == schema && ty.name == name)
    }

    /// Lists, on each enum and composite, the kept columns and the
    /// attributes whose type it is, leaving out those whose type the
    /// options set.
    fn find_users(&mut self, kept: &Kept<'_>) {
        let overrides = &self.overrides;
        let columns = kept
            .columns()
            .filter(|kept| overrides.of(kept.given, &kept.column.declared).is_none())
            .map(|kept| {
                (
                    Some((kept.label, kept.column.name.as_str())),
                    format!("{}.{}", kept.label, kept.column.name),
                    &kept.column.ty,
                )
            });
        let attributes = self.composites.iter().flat_map(|item| {
            let key = type_key(item.ty);

            item.fields
                .iter()
                .filter(|field| overrides.of(None, &field.attribute.declared).is_none())
                .map(move |field| {
                    (
                        None,
                        format!("{key}.{}", field.attribute.name),
                        &field.attribute.ty,
                    )
                })
        });
        let users: Vec<(Target, String)> = columns
            .chain(attributes)
            .filter_map(|(place, user, ty)| Some((self.target(place, ty)?, user)))
            .collect();

        for (target, user) in users {
            match target {
                Target::Enum(at) => self.enums[at].users.push(user),
                Target::Composite(at) => self.composites[at].users.push(user),
            }
        }
    }

    /// Lists, on each enum without a PostgreSQL type, the other enums with the same labels, by
    /// their place in [`Types::enums`].
    fn find_alike(&mut self) {
        let alike: Vec<Vec<usize>> = self
            .enums
            .iter()
            .enumerate()
            .map(|(at, item)| {
                self.enums
                    .iter()
                    .enumerate()
                    .filter(|(other_at, other)| {
                        *other_at != at
                            && item.ty.is_none()
                            && other.ty.is_none()
                            && other.labels.len() == item.labels.len()
                            && other.labels.iter().all(|label| item.labels.contains(label))
                    })
                    .map(|(other_at, _)| other_at)
                    .collect()
            })
            .collect();

        for (item, alike) in self.enums.iter_mut().zip(alike) {
            item.alike = alike;
        }
    }
}
