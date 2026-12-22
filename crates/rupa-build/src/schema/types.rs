//! The enums and composites of a schema, and the Rust type of every column
//! and attribute: a scalar, an array, a generated or the application's
//! enum, a set of one, a composite, or a domain's base type.

use std::collections::HashMap;
use std::ptr;

use rupa_migrate::schema::ColumnType;
use rupa_migrate::{
    DatabaseColumn, DatabaseColumnType, DatabaseSchema, DatabaseType, DatabaseTypeKind,
};

use super::model::{CompositeItem, EnumItem, EnumKind, Item};
use super::resolve::qualified;
use super::text::Site;
use super::{ColumnOptions, Named, SchemaError, SchemaOptions, composites, enums, rust_type, text};

/// The tables the options keep, and their columns that aren't skipped.
pub(super) struct Kept<'a> {
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
    labels: &'a [String],
}

/// What a column's type is made for.
#[derive(Debug, Clone, Copy)]
enum Target {
    Enum(usize),
    Composite(usize),
}

/// The enums and composites of a schema, and the options' database types.
pub(super) struct Types<'a> {
    pub(super) enums: Vec<EnumItem<'a>>,
    pub(super) composites: Vec<CompositeItem<'a>>,
    schema: &'a DatabaseSchema,
    database_types: Vec<(&'a str, String)>,
}

impl<'a> Kept<'a> {
    /// The tables of `schema`, which `labels` name, that `options` keep,
    /// once the columns they skip are found to be no key's and to be given
    /// no other option.
    pub(super) fn new(
        schema: &'a DatabaseSchema,
        options: &'a SchemaOptions,
        labels: &'a [String],
    ) -> Result<Self, SchemaError> {
        for (label, table_options) in &options.tables {
            let Some(table) = labels
                .iter()
                .position(|known| known == label)
                .map(|at| &schema.tables[at])
            else {
                continue;
            };

            for (column, column_options) in table_options.columns.iter().filter(|(_, c)| c.skip) {
                let other = column_options.name.is_some()
                    || column_options.ty.is_some()
                    || column_options.generated.is_some()
                    || !column_options.attributes.is_empty();

                if table.primary_key.contains(column) {
                    return Err(SchemaError::SkippedId {
                        table: label.clone(),
                        column: column.clone(),
                    });
                }

                if other {
                    return Err(SchemaError::SkippedColumn {
                        table: label.clone(),
                        column: column.clone(),
                    });
                }
            }
        }

        Ok(Self {
            schema,
            options,
            labels,
        })
    }

    /// The columns of the kept tables that aren't skipped, each with the
    /// label of its table.
    pub(super) fn columns(&self) -> impl Iterator<Item = (&'a str, &'a DatabaseColumn)> + '_ {
        self.schema
            .tables
            .iter()
            .zip(self.labels)
            .filter(|(_, label)| !self.options.skip.contains(label))
            .flat_map(move |(table, label)| {
                table
                    .columns
                    .iter()
                    .filter(move |column| !self.skipped(label, &column.name))
                    .map(move |column| (label.as_str(), column))
            })
    }

    /// Refuses `column` of `table` unless it exists and is kept.
    pub(super) fn check_column(&self, table: &str, column: &str) -> Result<(), SchemaError> {
        let named = || (table.to_owned(), column.to_owned());
        let Some(at) = self.labels.iter().position(|label| label == table) else {
            return Err(SchemaError::UnknownTable(table.to_owned()));
        };

        if self.options.skip.iter().any(|skipped| skipped == table) {
            return Err(SchemaError::SkippedTable(table.to_owned()));
        }

        if !self.schema.tables[at]
            .columns
            .iter()
            .any(|c| c.name == column)
        {
            let (table, column) = named();

            return Err(SchemaError::UnknownColumn { table, column });
        }

        if self.skipped(table, column) {
            let (table, column) = named();

            return Err(SchemaError::SkippedColumn { table, column });
        }

        Ok(())
    }

    fn skipped(&self, table: &str, column: &str) -> bool {
        self.options
            .tables
            .iter()
            .filter(|(label, _)| label == table)
            .flat_map(|(_, options)| &options.columns)
            .any(|(name, options): &(String, ColumnOptions)| name == column && options.skip)
    }
}

/// The enums and composites of `schema` with `options`, each with the
/// columns and attributes of its type.
pub(super) fn build<'a>(
    schema: &'a DatabaseSchema,
    options: &'a SchemaOptions,
    kept: &Kept<'a>,
) -> Result<Types<'a>, SchemaError> {
    let database_types = options
        .database_types
        .iter()
        .map(|(declared, rust)| {
            let site = Site::database_type("SchemaOptions::database_type", declared);

            Ok((declared.as_str(), text::rust_type(site, rust)?))
        })
        .collect::<Result<_, SchemaError>>()?;
    let mut types = Types {
        enums: enums::resolve(schema, options, kept)?,
        composites: composites::named(schema, options)?,
        schema,
        database_types,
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

        if let Some(ty) = given {
            let site = Site::column("ColumnOptions::ty", label, &column.name);

            return Ok((text::rust_type(site, ty)?, json));
        }

        if let Some(ty) = self.database_type(&column.declared) {
            return Ok((ty.to_owned(), json));
        }

        self.rust(Some((label, &column.name)), &column.ty)
            .map(|ty| (ty, false))
            .ok_or_else(|| SchemaError::UnmappedType {
                table: label.to_owned(),
                column: column.name.clone(),
                declared: column.declared.clone(),
            })
    }

    /// The type of `attribute` of the composite type `ty`, without its
    /// `Option`.
    pub(super) fn attribute_type(
        &self,
        ty: &str,
        attribute: &DatabaseColumn,
    ) -> Result<String, SchemaError> {
        if let Some(rust) = self.database_type(&attribute.declared) {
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
                match &self.declared(schema, name)?.kind {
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
            .map(|item| (&item.name, item.key().into(), "SchemaOptions::enumeration"));
        let composites = self.composites.iter().map(|item| {
            (
                &item.name,
                qualified(item.ty.schema.as_deref(), &item.ty.name),
                "CompositeOptions::name",
            )
        });
        let mut taken: HashMap<&str, String> = HashMap::new();

        for (rust, source, option) in tables.chain(enums).chain(composites) {
            if let Some(first) = taken.insert(rust, source.to_string()) {
                return Err(SchemaError::Collision {
                    what: Named::Type,
                    rust: rust.clone(),
                    first,
                    second: source.into_owned(),
                    option,
                });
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
                let declared = self.declared(schema, name)?;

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

    fn declared(&self, schema: &Option<String>, name: &str) -> Option<&'a DatabaseType> {
        self.schema
            .types
            .iter()
            .find(|ty| ty.schema == *schema && ty.name == name)
    }

    fn database_type(&self, declared: &str) -> Option<&str> {
        self.database_types
            .iter()
            .find(|(given, _)| given.eq_ignore_ascii_case(declared))
            .map(|(_, rust)| rust.as_str())
    }

    /// Lists, on each enum and composite, the kept columns and the
    /// attributes whose type it is.
    fn find_users(&mut self, kept: &Kept<'_>) {
        let columns = kept.columns().map(|(label, column)| {
            (
                Some((label, column.name.as_str())),
                format!("{label}.{}", column.name),
                &column.ty,
            )
        });
        let attributes = self.composites.iter().flat_map(|item| {
            let key = qualified(item.ty.schema.as_deref(), &item.ty.name);

            item.fields.iter().map(move |field| {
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

    /// Lists, on each MySQL enum, the other enums with the same labels.
    fn find_alike(&mut self) {
        let alike: Vec<Vec<String>> = self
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
                    .map(|(_, other)| other.name.clone())
                    .collect()
            })
            .collect();

        for (item, alike) in self.enums.iter_mut().zip(alike) {
            item.alike = alike;
        }
    }
}
