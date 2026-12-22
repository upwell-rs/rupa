//! Keys and checks that SQL adds and renames.

use crate::fold::generated::{NamedBy, borrowed};
use crate::fold::index::{IndexState, Source};
use crate::fold::names::{self, Name, Space};
use crate::fold::parts::{ConstraintState, KeyKind};
use crate::fold::sql::change::{NewKey, NewPart, References, Rule};
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind};
use crate::{DatabaseForeignKey, DatabaseIndex, Engine};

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

        self.sql_constraint(
            by,
            at,
            Added {
                named: NamedBy::of(key.name.as_deref()),
                name,
                kind: KeyKind::Check,
                columns,
                included: key.included.clone(),
            },
        )
    }

    /// Adds the constraint `added`.
    fn sql_constraint(&mut self, by: &M, at: usize, added: Added) -> Result<(), FoldErrorKind<M>> {
        let state = ConstraintState {
            made: self.named(by, at, added.named),
            name: added.name,
            kind: added.kind,
            columns: added.columns,
            included: added.included,
        };

        if added.named == NamedBy::Statement
            && let Some(name) = &state.name
        {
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
                    self.sql_constraint(by, at, Added::written(KeyKind::Primary, key))
                } else {
                    self.primary_key(by, at, None, key.columns, key.included);

                    Ok(())
                }
            }
            Rule::Unique if key.name.is_some() => {
                self.sql_constraint(by, at, Added::written(KeyKind::Unique, key))
            }
            Rule::Unique => {
                self.unnamed_unique(by, at, key.columns, key.included);

                Ok(())
            }
            Rule::Exclusion { parts, predicate } => {
                self.sql_exclusion(by, at, key.name, key.included, parts, predicate.as_deref())
            }
            Rule::Index { name, kind } => self.key_of_index(by, at, key.name, name, *kind),
            Rule::Check(_) | Rule::Foreign(_) | Rule::NotNull => Ok(()),
        }
    }

    fn sql_exclusion(
        &mut self,
        by: &M,
        at: usize,
        given: Option<String>,
        included: Vec<String>,
        parts: &[NewPart],
        predicate: Option<&str>,
    ) -> Result<(), FoldErrorKind<M>> {
        let named = NamedBy::of(given.as_deref());
        let name = given.unwrap_or_else(|| {
            names::postgres(
                &self.tables[at].name,
                Some(&labels(parts, &included)),
                "excl",
                |name| self.index_name_taken(at, name),
            )
        });
        let columns = parts
            .iter()
            .filter_map(|part| part.part.column().map(str::to_owned))
            .collect();
        let made = self.named(by, at, named);

        self.sql_constraint(
            by,
            at,
            Added {
                named,
                name: Some(name.clone()),
                kind: KeyKind::Exclusion,
                columns,
                included: included.clone(),
            },
        )?;
        self.tables[at].indexes.push(IndexState {
            made,
            index: DatabaseIndex {
                predicate: predicate.map(str::to_owned),
                ..DatabaseIndex::new(name, parts.iter().map(|part| part.part.clone()).collect())
            },
            source: Source::Read { included },
        });

        Ok(())
    }

    /// Makes the index `index` that of a key, which gives it the key's name.
    fn key_of_index(
        &mut self,
        by: &M,
        at: usize,
        given: Option<String>,
        index: &str,
        kind: KeyKind,
    ) -> Result<(), FoldErrorKind<M>> {
        let found = self.tables[at]
            .indexes
            .iter()
            .position(|own| own.is(self.engine, index));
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
        if kind == KeyKind::Primary {
            self.require(at, &columns)?;
        }

        if let Some(to) = given.as_deref().filter(|to| *to != index) {
            self.bury(Scope::Database, name, self.end(by, Some(to)));
        }

        let included = match owned.source {
            Source::Read { included } => included,
            _ => Vec::new(),
        };

        self.sql_constraint(
            by,
            at,
            Added {
                named: NamedBy::Statement,
                name: Some(given.unwrap_or_else(|| index.to_owned())),
                kind,
                columns,
                included,
            },
        )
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

/// A constraint SQL adds.
struct Added {
    /// Who gave it its name.
    named: NamedBy,
    /// `None` for a check the engine leaves without one.
    name: Option<String>,
    kind: KeyKind,
    columns: Vec<String>,
    included: Vec<String>,
}

impl Added {
    /// The constraint of `kind` over the columns of `key`.
    fn written(kind: KeyKind, key: NewKey) -> Self {
        Self {
            named: NamedBy::of(key.name.as_deref()),
            name: key.name,
            kind,
            columns: key.columns,
            included: key.included,
        }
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
