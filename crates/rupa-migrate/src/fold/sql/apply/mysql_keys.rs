//! Keys, indexes and checks as MySQL makes and names them.

use crate::fold::generated::{NamedBy, borrowed};
use crate::fold::index::{IndexState, Source};
use crate::fold::mysql::Numbered;
use crate::fold::names::{self, Name, Space};
use crate::fold::parts::{ConstraintState, ForeignKeyState, KeyKind};
use crate::fold::sql::change::{NewKey, References, Rule};
use crate::fold::sql::whole::IndexKey;
use crate::fold::state::Scope;
use crate::fold::{Context, FoldErrorKind};
use crate::{DatabaseForeignKey, DatabaseIndex, DatabaseIndexPart};

/// What MySQL calls the index of the primary key.
pub(super) const PRIMARY: &str = "PRIMARY";

/// What MySQL names an index after whose first part is an expression.
const EXPRESSION: &str = "functional_index";

/// The highest numbers in the names of a table's keys and checks before a
/// statement, after which it counts on.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Highest {
    foreign: u32,
    check: u32,
}

impl<M: Clone> Context<M> {
    pub(super) fn highest(&self, at: usize) -> Highest {
        Highest {
            foreign: self.tables[at].highest(Numbered::Foreign),
            check: self.tables[at].highest(Numbered::Check),
        }
    }

    /// Adds the keys of one statement to the table `at`. The indexes of
    /// foreign keys give way to others that serve as well, before any gets a
    /// name: one that no other needs may be named like an index of the table.
    pub(super) fn mysql_keys(
        &mut self,
        by: &M,
        at: usize,
        keys: &[NewKey],
        mut highest: Highest,
    ) -> Result<(), FoldErrorKind<M>> {
        let mut indexes = Vec::with_capacity(keys.len());

        for key in keys {
            indexes.push(match &key.rule {
                Rule::Indexed(index) => Some(self.index_of(by, at, index)?),
                _ => None,
            });
        }

        let explicit: Vec<Vec<&str>> = keys
            .iter()
            .filter(|key| key.rule == Rule::Primary)
            .map(|key| borrowed(&key.columns))
            .chain(indexes.iter().flatten().map(IndexState::leading))
            .collect();
        let served: Vec<bool> = keys
            .iter()
            .enumerate()
            .map(|(own, key)| {
                let columns = borrowed(&key.columns);

                self.is_served(at, &columns)
                    || explicit.iter().any(|key| self.starts(key, &columns))
                    || self.is_outdone(own, keys)
            })
            .collect();

        self.retire_for(at, &explicit);

        for ((key, index), served) in keys.iter().zip(indexes).zip(served) {
            match &key.rule {
                Rule::Primary => self.mysql_primary(by, at, key)?,
                Rule::Check(text) => {
                    self.mysql_check(by, at, key, text, &mut highest.check)?;
                }
                Rule::Foreign(references) => {
                    if !served {
                        self.index_for(by, at, key, references)?;
                    }

                    self.mysql_foreign_key(by, at, key, references, &mut highest.foreign)?;
                }
                _ => {}
            }

            if let Some(index) = index {
                self.put_index(by, at, key, index)?;
            }
        }

        Ok(())
    }

    /// Whether the index of the foreign key `own` of `keys` gives way to that of
    /// another of them, which has more columns or comes later with the same.
    fn is_outdone(&self, own: usize, keys: &[NewKey]) -> bool {
        let columns = borrowed(&keys[own].columns);

        keys.iter().enumerate().any(|(at, key)| {
            matches!(key.rule, Rule::Foreign(_))
                && (key.columns.len() > columns.len() || at > own)
                && self.starts(&borrowed(&key.columns), &columns)
        })
    }

    fn mysql_primary(&mut self, by: &M, at: usize, key: &NewKey) -> Result<(), FoldErrorKind<M>> {
        let primary = |own: &ConstraintState<M>| own.kind == KeyKind::Primary;
        let existing = self.tables[at].constraints.iter().find(|own| primary(own));

        self.fresh(
            existing.map(|own| &own.made),
            Scope::Table(at),
            Name::member(Space::Constraint, PRIMARY),
        )?;
        self.tables[at].constraints.retain(|own| !primary(own));
        self.require(at, &key.columns)?;

        let columns = self.all_spelled(at, &key.columns)?;

        self.primary_key(by, at, None, columns, Vec::new());

        Ok(())
    }

    fn mysql_check(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        text: &str,
        highest: &mut u32,
    ) -> Result<(), FoldErrorKind<M>> {
        let made = self.named(by, at, NamedBy::of(key.name.as_deref()));
        let name = key
            .name
            .clone()
            .unwrap_or_else(|| Numbered::Check.next(&self.tables[at].name, highest));
        let state = ConstraintState {
            made,
            name: Some(name.clone()),
            kind: KeyKind::Check,
            columns: self.columns_named(at, text),
            included: Vec::new(),
            text: Some(text.to_owned()),
        };

        self.fresh_constraint(at, &name, &state)?;
        self.push_constraint(at, state);

        Ok(())
    }

    /// Makes the index of the foreign key `key`, which takes its name.
    fn index_for(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        references: &References,
    ) -> Result<(), FoldErrorKind<M>> {
        let name = key.name.as_deref().or(references.index.as_deref());

        if let Some(name) = name {
            let columns = borrowed(&key.columns);
            let index = Name::member(Space::Index, name);
            let scope = Scope::Table(at);

            self.fresh(self.index_made(scope, index, &columns), scope, index)?;
        }

        let columns = self.all_spelled(at, &key.columns)?;

        self.implicit_index(by, at, &columns, name);

        Ok(())
    }

    fn mysql_foreign_key(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        references: &References,
        highest: &mut u32,
    ) -> Result<(), FoldErrorKind<M>> {
        let table = self.canonical(references.table.table());
        let columns = self.all_spelled(at, &key.columns)?;
        let referenced = match self.find_table(table) {
            Some(own) => self.all_spelled(own, &references.columns)?,
            None => references.columns.clone(),
        };
        let named = NamedBy::of(key.name.as_deref());
        let name = match &key.name {
            Some(name) => name.clone(),
            None => Numbered::Foreign.next(&self.tables[at].name, highest),
        };

        self.claim_constraint(at, &name)?;

        let made = self.named(by, at, named);

        self.tables[at].foreign_keys.push(ForeignKeyState {
            made,
            key: DatabaseForeignKey {
                name: Some(name),
                schema: table.schema.map(str::to_owned),
                on_delete: references.on_delete,
                on_update: references.on_update,
                ..DatabaseForeignKey::new(columns, table.name, referenced)
            },
        });

        Ok(())
    }

    /// The column `name` of the table `at` as the table spells it, whatever the
    /// case a key names it in.
    fn spelled(&mut self, at: usize, name: &str) -> Result<String, FoldErrorKind<M>> {
        let found = self.column(at, name)?;

        Ok(match found {
            Some(column) => self.tables[at].columns[column].column.name.clone(),
            None => name.to_owned(),
        })
    }

    fn all_spelled(
        &mut self,
        at: usize,
        names: &[String],
    ) -> Result<Vec<String>, FoldErrorKind<M>> {
        names.iter().map(|name| self.spelled(at, name)).collect()
    }

    /// The new index `index` of the table `at`, without its name.
    fn index_of(
        &mut self,
        by: &M,
        at: usize,
        index: &IndexKey,
    ) -> Result<IndexState<M>, FoldErrorKind<M>> {
        let mut parts = Vec::with_capacity(index.parts.len());

        for part in &index.parts {
            let mut part = part.clone();

            if let DatabaseIndexPart::Column(column) | DatabaseIndexPart::Prefix { column, .. } =
                &mut part
            {
                *column = self.spelled(at, column)?;
            }

            parts.push(self.shortened(at, part));
        }

        let unserving = self.all_spelled(at, &index.unserving)?;

        Ok(IndexState {
            made: self.made(by),
            index: DatabaseIndex {
                unique: index.unique,
                ..DatabaseIndex::new("", parts)
            },
            source: Source::Read {
                included: Vec::new(),
                unserving,
            },
        })
    }

    /// Adds `index`, which `key` asks for, to the table `at`.
    fn put_index(
        &mut self,
        by: &M,
        at: usize,
        key: &NewKey,
        mut index: IndexState<M>,
    ) -> Result<(), FoldErrorKind<M>> {
        let label = match index.index.parts.first() {
            Some(DatabaseIndexPart::Column(column) | DatabaseIndexPart::Prefix { column, .. }) => {
                column
            }
            _ => EXPRESSION,
        };
        let name = key.name.clone().unwrap_or_else(|| {
            names::mysql_index(label, |name| {
                name.eq_ignore_ascii_case(PRIMARY) || self.index_taken(&self.tables[at], name)
            })
        });
        let scope = Scope::Table(at);
        let member = Name::member(Space::Index, &name);

        self.fresh(self.index_made(scope, member, &[]), scope, member)?;
        self.forget_index(scope, member);
        self.unbury(scope, member);
        index.made = self.named(by, at, NamedBy::of(key.name.as_deref()));
        index.index.name.clone_from(&name);
        self.tables[at].indexes.push(index);

        Ok(())
    }
}
