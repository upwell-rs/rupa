//! What goes along with something that is dropped: what `CASCADE` reaches,
//! and the keys foreign keys rest on.

use crate::fold::generated::borrowed;
use crate::fold::names::{Name, Qualified, Space};
use crate::fold::parts::{ColumnState, KeyKind, Value};
use crate::fold::sql::change::{Drop, NOT_NULL};
use crate::fold::sql::mentions::{Strings, mentions};
use crate::fold::state::Scope;
use crate::fold::tables::references;
use crate::fold::types::Drops;
use crate::fold::{Context, FoldErrorKind, Mode};
use crate::{Engine, SchemaObject};

impl<M: Clone> Context<M> {
    /// Every column of a table and field of a type.
    pub(super) fn every_column(&self) -> impl Iterator<Item = &ColumnState<M>> {
        let fields = self.types.iter().flat_map(|ty| ty.body.fields());

        self.tables
            .iter()
            .flat_map(|table| &table.columns)
            .chain(fields)
    }

    /// Every default, computed value, check, and expression of an index.
    pub(super) fn expressions(&self) -> impl Iterator<Item = &str> {
        let checks = self.tables.iter().flat_map(|table| &table.constraints);
        let indexes = self.tables.iter().flat_map(|table| &table.indexes);

        self.every_column()
            .filter_map(|column| column.value.text())
            .chain(checks.filter_map(|check| check.text.as_deref()))
            .chain(indexes.flat_map(|index| index.expressions()))
    }

    /// Whether an expression names one of `names`, which aren't columns, by
    /// the name it has or had.
    fn is_named(&self, names: &[String]) -> bool {
        let names = self.with_former(names);
        let mut own = self
            .every_column()
            .filter(|column| column.value == Value::Sequence)
            .flat_map(|column| &column.sequences);

        own.any(|own| names.contains(&own.as_str()))
            || self
                .expressions()
                .any(|text| names.iter().any(|name| mentions(text, name, Strings::All)))
    }

    /// Functions or sequences `names` go with `CASCADE`, and with them
    /// whatever names them, which when checking may be anything.
    pub(super) fn sql_drop_named(&mut self, names: &[String]) -> Result<(), FoldErrorKind<M>> {
        if self.mode == Mode::Check {
            self.uncertain();

            return Ok(());
        }

        self.reached(names)
    }

    /// What `names` were is gone with `CASCADE`. What still names one of them,
    /// or calls a function that does, went along or lost its value, and it
    /// can't be told which.
    pub(super) fn reached(&mut self, names: &[String]) -> Result<(), FoldErrorKind<M>> {
        let along = self.functions_of(names);

        if self.is_named(names) || self.is_named(&along) || self.calls_unknown() {
            self.unreadable()
        } else {
            Ok(())
        }
    }

    /// Drops views, with `CASCADE` before what uses them.
    pub(super) fn sql_drop_asides(&mut self, dropped: &Drop) -> Result<(), FoldErrorKind<M>> {
        if dropped.drops == Drops::Cascade {
            let gone: Vec<_> = dropped
                .names
                .iter()
                .filter(|own| !self.is_missing(own.table()))
                .map(|own| own.name.clone())
                .collect();

            self.reached_from(&gone, Vec::new())?;
        }

        self.drop_asides(dropped);

        Ok(())
    }

    /// The schemas `schemas` go with all they hold, or the one is renamed to
    /// `to`.
    pub(super) fn sql_schemas(
        &mut self,
        schemas: &[String],
        to: Option<&str>,
    ) -> Result<(), FoldErrorKind<M>> {
        let hit = |own: Option<&str>| {
            schemas
                .iter()
                .any(|name| self.canonical_schema(name) == own)
        };
        let used = self
            .every_column()
            .filter_map(|column| column.uses.as_ref())
            .any(|used| hit(used.ty.schema.as_deref()));
        let along = match to {
            Some(_) => Vec::new(),
            None => self.functions_of(schemas),
        };
        let known = !self.tables.is_empty() || !self.types.is_empty();
        let holding = self.tables.iter().any(|table| hit(table.schema.as_deref()))
            || self.types.iter().any(|ty| hit(ty.ty.schema.as_deref()))
            || used
            || (known && hit(None))
            || self.is_named(schemas)
            || self.is_named(&along);

        if holding || self.mode == Mode::Check {
            self.unreadable()?;
        }

        for name in schemas {
            self.reader
                .asides
                .end_schema(self.canonical_schema(name), to);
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

    /// Drops the column `name` with all that `CASCADE` takes along.
    pub(in crate::fold) fn take_column(
        &mut self,
        by: &M,
        table: Name<'_>,
        name: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        match self.find_table(table) {
            Some(at) => self.sql_drop_column(by, at, table, name, Drops::Cascade),
            None => self.drop_column(by, table, name),
        }
    }

    /// Drops the column `name`, and with `CASCADE` those computed from it and
    /// what rests on its keys and sequences. The text of an expression only
    /// shows which words can be columns, so when checking how those went isn't
    /// certain.
    pub(super) fn sql_drop_column(
        &mut self,
        by: &M,
        at: usize,
        table: Name<'_>,
        name: &str,
        drops: Drops,
    ) -> Result<(), FoldErrorKind<M>> {
        let computed = self.computed_from(at, name);

        if self.mode == Mode::Fold
            && drops == Drops::Alone
            && let Some(user) = computed.first()
        {
            let member = |name| self.object(Scope::Table(at), Self::column_name(name));

            return Err(FoldErrorKind::InUse {
                object: member(name),
                user: member(user),
            });
        }

        if let Some(user) = self.holder(at, name) {
            return Err(FoldErrorKind::InUse {
                object: self.object(Scope::Table(at), Self::column_name(name)),
                user,
            });
        }

        let mut sequences = self
            .find_column(at, name)
            .filter(|_| drops == Drops::Cascade)
            .map(|column| self.tables[at].columns[column].sequences.clone())
            .unwrap_or_default();

        if drops == Drops::Cascade {
            for key in self.keys_beside(at, name) {
                self.release(at, &key)?;
            }
        }

        self.drop_column(by, table, name)?;

        for column in computed {
            self.drop_column(by, table, &column)?;

            if self.mode == Mode::Check {
                self.bury(Scope::Table(at), Self::column_name(&column), None);
            }
        }

        if drops == Drops::Cascade {
            sequences.extend(self.functions_of(&[name.to_owned()]));
            self.reached(&sequences)?;
        }

        Ok(())
    }

    /// What keeps SQLite from dropping `column` of the table `at` when a schema
    /// is built: an index, or the table itself for one of its keys.
    fn holder(&self, at: usize, column: &str) -> Option<SchemaObject> {
        let engine = self.engine;
        let table = &self.tables[at];
        let same = |own: &str| self.same(Space::Column, own, column);

        if self.mode != Mode::Fold || engine != Engine::Sqlite {
            return None;
        }

        let keyed = table
            .constraints
            .iter()
            .any(|own| own.kind.is_indexed() && own.columns.iter().any(|own| same(own)));

        if keyed {
            return Some(self.object(Scope::Database, table.name()));
        }

        let index = table
            .indexes
            .iter()
            .find(|own| own.depends(engine, same).is_some())?;

        Some(self.object(
            Scope::Indexes(&table.name),
            Name::member(Space::Index, &index.index.name),
        ))
    }

    /// The columns of each key of the table `at` whose index holds `column`
    /// beside them.
    fn keys_beside(&self, at: usize, column: &str) -> Vec<Vec<String>> {
        let table = &self.tables[at];
        let beside = |included: &[String]| included.iter().any(|own| own == column);
        let keys = table
            .constraints
            .iter()
            .filter(|own| beside(&own.included))
            .map(|own| own.columns.clone());
        let indexes = table
            .indexes
            .iter()
            .filter(|own| beside(own.included()))
            .filter_map(|own| own.referable())
            .map(|columns| columns.into_iter().map(str::to_owned).collect());

        keys.chain(indexes).collect()
    }

    /// Drops the foreign keys that rest on the key or unique index over
    /// `columns` of the table `at`, which goes with `CASCADE`. PostgreSQL
    /// picks one if several serve, which isn't followed.
    pub(super) fn release(
        &mut self,
        at: usize,
        columns: &[String],
    ) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;
        let columns = sorted(borrowed(columns));
        let table = &self.tables[at];
        let name = Qualified::from(table.name());
        let keys = table
            .constraints
            .iter()
            .filter(|own| matches!(own.kind, KeyKind::Primary | KeyKind::Unique))
            .map(|own| borrowed(&own.columns));
        let indexes = table.indexes.iter().filter_map(|own| own.referable());
        let serving = keys
            .chain(indexes)
            .map(sorted)
            .filter(|own| *own == columns);
        let several = serving.count() > 1;
        let referenced = self
            .tables
            .iter()
            .flat_map(|table| &table.foreign_keys)
            .any(|own| {
                references(engine, &own.key, name.table())
                    && sorted(borrowed(&own.key.references)) == columns
            });

        if several && referenced {
            return self.unreadable();
        }

        self.drop_references(name.table(), |own| sorted(borrowed(own)) == columns);

        Ok(())
    }

    pub(super) fn sql_drop_constraint(
        &mut self,
        by: &M,
        at: usize,
        table: Name<'_>,
        name: &str,
        if_exists: bool,
        drops: Drops,
    ) -> Result<(), FoldErrorKind<M>> {
        let known = self.has_constraint(at, name);

        if !known && name.contains(NOT_NULL) {
            return self.unreadable();
        }

        if !known && if_exists {
            return Ok(());
        }

        let (kind, columns) = self.tables[at]
            .constraints
            .iter()
            .find(|own| own.is(self.engine, name))
            .map(|own| (own.kind, own.columns.clone()))
            .unzip();
        let columns = columns.unwrap_or_default();

        if drops == Drops::Cascade && matches!(kind, Some(KeyKind::Primary | KeyKind::Unique)) {
            self.release(at, &columns)?;
        }

        self.drop_constraint(by, table, name, KeyKind::Check)?;

        if kind == Some(KeyKind::NotNull) {
            for name in columns {
                if let Some(column) = self.find_column(at, &name) {
                    self.tables[at].columns[column].column.nullable = true;
                }
            }
        }

        Ok(())
    }
}

/// `names` in an order of their own, to compare two lists regardless of
/// theirs.
fn sorted(mut names: Vec<&str>) -> Vec<&str> {
    names.sort_unstable();

    names
}
