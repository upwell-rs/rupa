//! Schemas, which go with all they hold.

use crate::fold::names::{Name, Qualified, Space};
use crate::fold::sql::lifetime::TEMPORARY;
use crate::fold::sql::objects::{Key, Kind, Object, Target};
use crate::fold::{Context, FoldErrorKind, Mode};
use crate::{Engine, ObjectKind};

/// The start of the names of PostgreSQL's own schemas, but for one.
const OWN_SCHEMAS: &str = "pg_";

impl<M: Clone> Context<M> {
    /// Refuses the schema `schema` if a certain step dropped or renamed it.
    pub(super) fn schema_not_gone(&self, schema: &str) -> Result<(), FoldErrorKind<M>> {
        let gone = self
            .reader
            .objects
            .gone
            .iter()
            .find(|own| own.key.is(ObjectKind::Schema) && own.key.name.name == schema);

        match gone.and_then(|own| Some((own, own.end.as_ref()?))) {
            Some((own, end)) if end.since == self.epoch => Err(end.refuse(own.key.object())),
            _ => Ok(()),
        }
    }

    /// Whether `schema` is one of the engine's own, which no migration makes.
    pub(super) fn is_own_schema(&self, schema: Option<&str>) -> bool {
        self.engine == Engine::Postgres
            && schema.is_some_and(|schema| {
                schema == "information_schema"
                    || (schema != TEMPORARY && schema.starts_with(OWN_SCHEMAS))
            })
    }

    /// The schemas `schemas` go with `CASCADE`.
    pub(super) fn drop_schemas(
        &mut self,
        by: &M,
        schemas: &[String],
    ) -> Result<(), FoldErrorKind<M>> {
        self.leave_schemas(schemas)?;

        for schema in schemas {
            let own = self.canonical_schema(schema).map(str::to_owned);
            let inside: Vec<_> = self
                .reader
                .objects
                .living
                .iter()
                .filter(|own_object| {
                    let key = &own_object.key;

                    matches!(key.kind, Kind::Object(kind) if kind != ObjectKind::Schema && kind != ObjectKind::Extension)
                        && key.name.schema == own
                })
                .map(|own| own.key.clone())
                .collect();
            let mut targets: Vec<_> = inside.iter().map(|key| self.target(key)).collect();

            for key in inside {
                self.remove(by, key);
            }

            targets.push(Target::Schema(schema.clone()));
            self.take_along(by, targets)?;

            let key = Key::new(
                Kind::Object(ObjectKind::Schema),
                Qualified {
                    schema: None,
                    name: schema.clone(),
                },
            );

            self.remove(by, key);
        }

        Ok(())
    }

    /// Follows the schema `schema` to the name `to` in what it holds and what
    /// names that. What is in `public` is kept without a schema, as are names
    /// that aren't in any, so none of it can be followed out of there.
    pub(super) fn rename_schema(
        &mut self,
        schema: &str,
        new: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        self.leave_schemas(&[schema.to_owned()])?;

        let from = self.canonical_schema(schema).map(str::to_owned);
        let to = self.canonical_schema(new).map(str::to_owned);
        let inside = |own: &Object<M>| {
            let schemaless = own.key.is(ObjectKind::Schema) || own.key.is(ObjectKind::Extension);

            own.key.name.schema.is_none() && !schemaless
        };
        let homeless =
            |own: &Object<M>| own.key.is(ObjectKind::Extension) && own.links.home.is_none();

        if from.is_none()
            && self
                .reader
                .objects
                .living
                .iter()
                .any(|own| inside(own) || homeless(own))
        {
            self.unreadable()?;
        }

        for own in &mut self.reader.objects.living {
            let arguments = own.key.arguments.iter_mut().flat_map(|own| own.each_mut());
            let types = arguments.filter_map(|own| own.ty_mut());
            let names = own
                .links
                .each_mut()
                .chain(&mut own.key.on)
                .chain([&mut own.key.name])
                .chain(types);

            for name in names.filter(|name| name.schema.is_some() && name.schema == from) {
                name.schema.clone_from(&to);
            }

            if own.links.home.as_deref() == Some(schema) {
                own.links.home = Some(new.to_owned());
            }
        }

        Ok(())
    }

    /// Refuses to drop or rename `schemas` if a table, a type or an expression
    /// is or names something in one, since those aren't followed.
    fn leave_schemas(&mut self, schemas: &[String]) -> Result<(), FoldErrorKind<M>> {
        let hit = |own: Option<&str>| {
            schemas
                .iter()
                .any(|name| self.canonical_schema(name) == own)
        };
        let used = self
            .every_column()
            .filter_map(|column| column.uses.as_ref())
            .any(|used| hit(used.ty.schema.as_deref()));
        let own = hit(None);
        let known = !self.tables.is_empty() || !self.types.is_empty();
        let elsewhere = self
            .reader
            .objects
            .living
            .iter()
            .any(|own| own.key.name.schema.is_some());
        let names: Vec<_> = schemas.iter().map(String::as_str).collect();
        let holding = self.tables.iter().any(|table| hit(table.schema.as_deref()))
            || self.types.iter().any(|ty| hit(ty.ty.schema.as_deref()))
            || used
            || (own && (known || elsewhere))
            || self.is_named(&names);

        if holding || self.mode == Mode::Check {
            self.unreadable()?;
        }

        Ok(())
    }

    /// `schema` as the schema built so far has it.
    fn canonical_schema<'n>(&self, schema: &'n str) -> Option<&'n str> {
        self.canonical(Name {
            space: Space::Table,
            schema: Some(schema),
            name: "",
        })
        .schema
    }
}
