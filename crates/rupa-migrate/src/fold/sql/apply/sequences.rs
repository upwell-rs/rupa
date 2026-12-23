//! Sequences that belong to a column, which go with it.

use crate::ObjectKind;
use crate::fold::sql::named::Owner;
use crate::fold::sql::objects::{Key, Kind, Links, Object};
use crate::fold::{Context, FoldErrorKind, Mode};

impl<M: Clone> Context<M> {
    /// The column `owner` names by the positions of its table and itself,
    /// refusing one that is gone.
    pub(super) fn owning(
        &mut self,
        owner: &Owner,
    ) -> Result<Option<(usize, usize)>, FoldErrorKind<M>> {
        if self.is_aside(owner.table.table()) {
            return Ok(None);
        }

        let Some(table) = self.table(self.canonical(owner.table.table()))? else {
            return Ok(None);
        };

        Ok(self
            .column(table, &owner.column)?
            .map(|column| (table, column)))
    }

    /// Gives the sequence `key`, which there is, to `owner`, or to none.
    pub(super) fn give_sequence(
        &mut self,
        by: &M,
        key: &Key,
        owner: Option<&Owner>,
    ) -> Result<(), FoldErrorKind<M>> {
        let owning = match owner {
            Some(owner) => self.owning(owner)?,
            None => None,
        };
        let known = self
            .reader
            .objects
            .relation(self.engine, key.name.table())
            .map(|own| own.made.clone());
        let mut made = known.unwrap_or_else(|| self.made(by));

        self.forget_aside(key.name.table());

        if let Some((table, column)) = owning {
            self.tables[table].columns[column]
                .sequences
                .insert(0, key.name.name.clone());

            return Ok(());
        }

        if owner.is_some() && self.mode == Mode::Check {
            made.doubt();
        }

        let key = Key::new(Kind::Object(ObjectKind::Sequence), key.name.clone());

        self.reader
            .objects
            .living
            .push(Object::new(made, key, Links::new()));

        Ok(())
    }
}
