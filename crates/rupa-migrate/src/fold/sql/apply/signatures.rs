//! The types routines take and give, and the columns a query reads.

use crate::ObjectKind;
use crate::fold::names::Name;
use crate::fold::parts::{Form, Value};
use crate::fold::sql::change::{BaseType, DataType};
use crate::fold::sql::named::{NewObject, Parameter, ParameterType, Way};
use crate::fold::sql::objects::{Argument, Arguments, Kind, Links};
use crate::fold::{Context, FoldErrorKind, SchemaObject};

impl<M: Clone> Context<M> {
    /// What a routine of `kind` with `parameters` takes.
    pub(super) fn arguments(&self, kind: Kind, parameters: &[Parameter]) -> Arguments {
        let by_all = matches!(kind, Kind::Object(ObjectKind::Procedure) | Kind::Routine);

        Arguments {
            inputs: parameters
                .iter()
                .filter(|own| own.way == Way::In)
                .map(|own| self.argument(&own.ty))
                .collect(),
            all: by_all.then(|| {
                parameters
                    .iter()
                    .map(|own| self.argument(&own.ty))
                    .collect()
            }),
        }
    }

    fn argument(&self, ty: &ParameterType) -> Argument {
        match ty {
            ParameterType::Type(ty) => match &ty.base {
                BaseType::BuiltIn(spelled) => built_in(spelled, ty.array),
                BaseType::Named { name, .. } => Argument::Named {
                    ty: self.canonical(name.ty()).into(),
                    array: ty.array,
                },
            },
            ParameterType::Column { table, column } => self
                .find_table(self.canonical(table.table()))
                .and_then(|at| {
                    let column = &self.tables[at].columns[self.find_column(at, column)?];

                    Some(match &column.uses {
                        Some(used) => Argument::Named {
                            ty: used.ty.clone(),
                            array: used.form == Form::Array,
                        },
                        None => {
                            let declared = column.column.declared.as_str();
                            let element = declared.strip_suffix("[]");

                            built_in(element.unwrap_or(declared), element.is_some())
                        }
                    })
                })
                .unwrap_or(Argument::Unknown),
            ParameterType::Unknown => Argument::Unknown,
        }
    }

    /// Refuses a parameter of a type that is certainly gone.
    pub(super) fn takes_nothing_gone(
        &self,
        parameters: &[Parameter],
    ) -> Result<(), FoldErrorKind<M>> {
        parameters
            .iter()
            .filter(|own| own.way == Way::In)
            .filter_map(|own| match &own.ty {
                ParameterType::Type(DataType {
                    base: BaseType::Named { name, .. },
                    ..
                }) => Some(self.canonical(name.ty())),
                _ => None,
            })
            .filter(|&name| self.find_type(name).is_none())
            .try_for_each(|name| self.not_gone(name))
    }

    /// Adds the types `new` gives to its `links`, and those it only gives
    /// through a parameter.
    pub(super) fn add_types(&self, links: &mut Links, new: &NewObject) {
        let given = new
            .named
            .parameters
            .iter()
            .flatten()
            .filter(|own| own.way == Way::Out)
            .map(|own| &own.ty)
            .chain(&new.gives);

        for ty in given {
            match self.argument(ty) {
                Argument::Named { ty, .. } => links.types.push(ty),
                Argument::BuiltIn(_) => {}
                Argument::Unknown => links.unsure = true,
            }
        }
    }

    /// Adds the columns `*` stands for in a query to its `links`, for the
    /// tables that are known.
    pub(super) fn expand(&self, links: &mut Links) {
        let known = links
            .reads
            .iter()
            .filter_map(|name| self.find_table(name.table()))
            .flat_map(|at| &self.tables[at].columns)
            .map(|column| column.column.name.clone());

        links.columns.extend(known);
    }

    /// Whether the relation `name` has a column `column`, or isn't a table
    /// whose columns are known.
    pub(super) fn may_have(&self, name: Name<'_>, column: &str) -> bool {
        self.find_table(name)
            .is_none_or(|at| self.find_column(at, column).is_some())
    }

    /// Every default, computed value, check and index expression that is
    /// certain, with what it is of.
    pub(super) fn certain_expressions(&self) -> impl Iterator<Item = (SchemaObject, &str)> {
        let epoch = self.epoch;

        self.tables.iter().flat_map(move |table| {
            let columns = table
                .columns
                .iter()
                .filter(move |own| own.made.certain(epoch) && own.value != Value::Sequence)
                .filter_map(|own| {
                    let object = SchemaObject::Column {
                        table: table.name.clone(),
                        column: own.column.name.clone(),
                    };

                    Some((object, own.value.text()?))
                });
            let checks = table
                .constraints
                .iter()
                .filter(move |own| own.made.certain(epoch))
                .filter_map(|own| {
                    let object = match &own.name {
                        Some(name) => SchemaObject::Constraint {
                            table: table.name.clone(),
                            name: name.clone(),
                        },
                        None => SchemaObject::Table {
                            schema: table.schema.clone(),
                            name: table.name.clone(),
                        },
                    };

                    Some((object, own.text.as_deref()?))
                });
            let indexes = table
                .indexes
                .iter()
                .filter(move |own| own.made.certain(epoch))
                .flat_map(|own| {
                    own.expressions().map(|text| {
                        let object = SchemaObject::Index {
                            table: table.name.clone(),
                            name: own.index.name.clone(),
                        };

                        (object, text)
                    })
                });

            columns.chain(checks).chain(indexes)
        })
    }
}

/// The argument of the built-in type `spelled`, without what stands in
/// parentheses, which isn't part of a signature.
fn built_in(spelled: &str, array: bool) -> Argument {
    let bare = match (spelled.find('('), spelled.rfind(')')) {
        (Some(from), Some(to)) => format!("{}{}", &spelled[..from], &spelled[to + 1..]),
        _ => spelled.to_owned(),
    };
    let bare = match bare.as_str() {
        "bpchar" => "character",
        own if own.starts_with("interval") => "interval",
        own => own,
    };

    Argument::BuiltIn(format!("{bare}{}", if array { "[]" } else { "" }))
}
