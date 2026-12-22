//! Keys and checks that SQL adds and renames.

use crate::fold::generated::borrowed;
use crate::fold::index::{IndexState, Source};
use crate::fold::names::{self, Name, Space};
use crate::fold::parts::{ConstraintState, KeyKind};
use crate::fold::sql::change::{NewKey, NewPart, References, Rule};
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind};
use crate::{DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart, Engine};

impl<M: Clone> Context<M> {
    /// Adds the keys of one statement to the table `at`, in the order
    /// PostgreSQL names them: checks, then the primary key, the other keys
    /// with an index, and foreign keys.
    pub(super) fn sql_keys(
        &mut self,
        by: &M,
        at: usize,
        keys: &[NewKey],
    ) -> Result<(), FoldErrorKind<M>> {
        for key in keys {
            match &key.rule {
                Rule::Check(text) => self.sql_check(by, at, key, text)?,
                Rule::NotNull => {
                    self.require(at, &key.columns)?;
                    self.name_not_null(by, at, key);
                }
                _ => {}
            }
        }

        for key in merged(keys) {
            self.sql_index_key(by, at, key)?;
        }

        for key in keys {
            if let Rule::Foreign(references) = &key.rule {
                self.sql_foreign_key(by, at, key, references)?;
            }
        }

        Ok(())
    }

    /// Makes `columns` of the table `at` refuse `NULL`.
    fn require(&mut self, at: usize, columns: &[String]) -> Result<(), FoldErrorKind<M>> {
        for name in columns {
            if let Some(column) = self.column(at, name)? {
                self.tables[at].columns[column].column.nullable = false;
            }
        }

        Ok(())
    }

    /// Keeps the name of the `NOT NULL` constraint `key`. Before 18 PostgreSQL
    /// forgets it, so that another constraint may have it too.
    fn name_not_null(&mut self, by: &M, at: usize, key: &NewKey) {
        if let Some(name) = &key.name {
            let mut made = self.made(by);

            made.doubt();
            self.tables[at].constraints.push(ConstraintState {
                made,
                name: Some(name.clone()),
                kind: KeyKind::NotNull,
                columns: key.columns.clone(),
                included: Vec::new(),
            });
        }
    }

    fn sql_check(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        text: &str,
    ) -> Result<(), FoldErrorKind<M>> {
        let columns = self.columns_named(at, text);
        let only = match columns.as_slice() {
            [only] => Some(only.as_str()),
            _ => None,
        };
        let name = key.name.clone().or_else(|| {
            (self.engine == Engine::Postgres).then(|| {
                names::postgres(&self.tables[at].name, only, "check", |name| {
                    self.constraint_taken(at, name)
                })
            })
        });

        self.sql_constraint(by, at, key, name, (KeyKind::Check, columns))
    }

    /// Adds a constraint named `name`, which `key` may have left to the
    /// engine.
    fn sql_constraint(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        name: Option<String>,
        (kind, columns): (KeyKind, Vec<String>),
    ) -> Result<(), FoldErrorKind<M>> {
        let state = ConstraintState {
            made: self.named(by, at, key.name.is_some()),
            name,
            kind,
            columns,
            included: key.included.clone(),
        };

        if let Some(name) = &key.name {
            self.fresh_constraint(at, name, &state)?;
        }

        self.push_constraint(at, state);

        Ok(())
    }

    /// Adds a key that an index enforces.
    fn sql_index_key(&mut self, by: &M, at: usize, key: NewKey) -> Result<(), FoldErrorKind<M>> {
        for column in key.columns.iter().chain(&key.included) {
            self.column(at, column)?;
        }

        match &key.rule {
            Rule::Primary => {
                self.require(at, &key.columns)?;

                if key.name.is_some() {
                    let columns = (KeyKind::Primary, key.columns.clone());

                    self.sql_constraint(by, at, &key, key.name.clone(), columns)
                } else {
                    self.primary_key(by, at, None, key.columns, key.included);

                    Ok(())
                }
            }
            Rule::Unique if key.name.is_some() => {
                let columns = (KeyKind::Unique, key.columns.clone());

                self.sql_constraint(by, at, &key, key.name.clone(), columns)
            }
            Rule::Unique => {
                self.unnamed_unique(by, at, key.columns, key.included);

                Ok(())
            }
            Rule::Exclusion { parts, predicate } => {
                self.sql_exclusion(by, at, &key, parts, predicate.as_deref())
            }
            Rule::Index { name, primary } => self.key_of_index(by, at, &key, name, *primary),
            Rule::Check(_) | Rule::Foreign(_) | Rule::NotNull => Ok(()),
        }
    }

    fn sql_exclusion(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        parts: &[NewPart],
        predicate: Option<&str>,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = key.name.clone().unwrap_or_else(|| {
            names::postgres(
                &self.tables[at].name,
                Some(&labels(parts, &key.included)),
                "excl",
                |name| self.index_name_taken(at, name),
            )
        });
        let columns = parts
            .iter()
            .filter_map(|part| match &part.part {
                DatabaseIndexPart::Column(column) => Some(column.clone()),
                _ => None,
            })
            .collect();
        let made = self.named(by, at, key.name.is_some());

        self.sql_constraint(
            by,
            at,
            key,
            Some(name.clone()),
            (KeyKind::Exclusion, columns),
        )?;
        self.tables[at].indexes.push(IndexState {
            made,
            index: DatabaseIndex {
                predicate: predicate.map(str::to_owned),
                ..DatabaseIndex::new(name, parts.iter().map(|part| part.part.clone()).collect())
            },
            source: Source::Read {
                included: key.included.clone(),
            },
        });

        Ok(())
    }

    /// Makes the index `index` that of a key, which gives it the key's name.
    fn key_of_index(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        index: &str,
        primary: bool,
    ) -> Result<(), FoldErrorKind<M>> {
        let engine = self.engine;
        let found = self.tables[at]
            .indexes
            .iter()
            .position(|own| names::same(engine, Space::Index, &own.index.name, index));
        let schema = self.tables[at].schema.clone();
        let name = Name {
            space: Space::Index,
            schema: schema.as_deref(),
            name: index,
        };
        let table = self.tables[at].name.clone();
        let Some(found) = self.resolve(found, Scope::Indexes(&table), name)? else {
            return Ok(());
        };
        let owned = self.tables[at].indexes.remove(found);
        let columns: Vec<String> = owned
            .columns()
            .unwrap_or_default()
            .into_iter()
            .map(str::to_owned)
            .collect();
        let kind = if primary {
            KeyKind::Primary
        } else {
            KeyKind::Unique
        };

        if primary {
            self.require(at, &columns)?;
        }

        if let Some(to) = key.name.as_deref().filter(|to| *to != index) {
            self.bury(Scope::Database, name, self.end(by, Some(to)));
        }

        let named = NewKey {
            name: Some(key.name.clone().unwrap_or_else(|| index.to_owned())),
            included: match owned.source {
                Source::Read { included } => included,
                _ => Vec::new(),
            },
            ..key.clone()
        };

        self.sql_constraint(by, at, &named, named.name.clone(), (kind, columns))
    }

    fn sql_foreign_key(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        references: &References,
    ) -> Result<(), FoldErrorKind<M>> {
        let table = self.canonical(references.table.table());

        for column in &key.columns {
            self.column(at, column)?;
        }

        let columns = match self.find_table(table) {
            Some(own) if references.columns.is_empty() => self.tables[own].primary_key().to_vec(),
            _ => references.columns.clone(),
        };

        if let Some(name) = &key.name {
            self.unbury(Scope::Table(at), Name::member(Space::Constraint, name));
        }

        self.foreign_key(
            by,
            at,
            DatabaseForeignKey {
                name: key.name.clone(),
                schema: table.schema.map(str::to_owned),
                on_delete: references.on_delete,
                on_update: references.on_update,
                ..DatabaseForeignKey::new(key.columns.clone(), table.name, columns)
            },
        );

        Ok(())
    }

    /// Checks that what a foreign key references lives.
    pub(super) fn sql_referenced(
        &mut self,
        references: &References,
    ) -> Result<(), FoldErrorKind<M>> {
        let table = self.canonical(references.table.table());

        self.referenced(table, &borrowed(&references.columns))
    }
}

/// What the parts of a key and the columns beside it are called together. A
/// name that comes again is numbered.
pub(super) fn labels(parts: &[NewPart], included: &[String]) -> String {
    let mut labels: Vec<String> = Vec::with_capacity(parts.len() + included.len());
    let all = parts.iter().map(|part| &part.label).chain(included);

    for label in all {
        let mut own = label.clone();
        let mut number = 0;

        while labels.contains(&own) {
            number += 1;
            own = format!("{label}{number}");
        }

        labels.push(own);
    }

    labels.join("_")
}

/// The keys with an index out of `keys`, the primary one first. PostgreSQL
/// makes one of those that ask for the same, with the first name given.
fn merged(keys: &[NewKey]) -> Vec<NewKey> {
    let mut found: Vec<NewKey> = Vec::new();
    let primary = |key: &&NewKey| key.rule == Rule::Primary;
    let others = keys.iter().filter(|key| {
        matches!(
            key.rule,
            Rule::Unique | Rule::Exclusion { .. } | Rule::Index { .. }
        )
    });

    for key in keys.iter().filter(primary).chain(others) {
        let prior = found.iter_mut().find(|prior| {
            key.rule == Rule::Unique
                && matches!(prior.rule, Rule::Primary | Rule::Unique)
                && prior.columns == key.columns
                && prior.included == key.included
                && prior.timing == key.timing
        });

        match prior {
            Some(prior) => prior.name = prior.name.take().or_else(|| key.name.clone()),
            None => found.push(key.clone()),
        }
    }

    found
}
