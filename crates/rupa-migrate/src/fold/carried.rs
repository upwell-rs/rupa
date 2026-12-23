//! The bits of rows that SQL carries over. It can copy the sets of a column
//! elsewhere, and into another column or the same one made again, long after
//! the enum they are of is gone. The fold follows columns and no rows, so it
//! takes them to come back where SQL names the table of a column that has the
//! name of theirs, or that is a set of an enum with the name of theirs.

use super::Context;
use super::enum_bits::{EnumBits, is_home};
use super::label_bit::Kept;
use super::labels::LabelChange;
use super::names::{self, Name, Qualified, Space};
use super::parts::{ColumnState, Form};
use crate::{DatabaseColumnType, Engine};

/// By which name sets are known, which others can have after them.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) enum SetName {
    /// That of their enum.
    Enum(Qualified),
    /// That of their column.
    Column { table: Qualified, column: String },
}

/// The bits of sets that SQL may have copied, and that nothing has any more
/// under the name they had.
#[derive(Debug, Clone)]
pub(super) struct Carried {
    name: SetName,
    /// The enum they were of, if it has a name.
    ty: Option<Qualified>,
    kept: Kept,
}

impl SetName {
    fn column(table: Name<'_>, column: &str) -> Self {
        Self::Column {
            table: table.into(),
            column: column.to_owned(),
        }
    }

    /// Whether the sets in the column `state` of `table` have the name.
    fn is_of<M>(&self, engine: Engine, table: Name<'_>, state: &ColumnState<M>) -> bool {
        match self {
            Self::Enum(ty) => {
                let used = state.uses.as_ref();

                used.is_some_and(|used| used.is_set_of(engine, ty.ty()))
            }
            Self::Column { table: own, column } => {
                is_home(engine, own.table(), table)
                    && names::same(engine, Space::Column, column, &state.column.name)
            }
        }
    }
}

impl Carried {
    /// Whether these are sets of the enum `ty`, by the name they had last.
    fn is_of_enum(&self, engine: Engine, ty: Name<'_>) -> bool {
        self.ty
            .as_ref()
            .is_some_and(|own| is_home(engine, own.ty(), ty))
    }

    /// Whether the rows may come back into the column `state` of `table`. One
    /// that is made again of the enum it was of has the bits of that.
    fn fits<M>(&self, engine: Engine, table: Name<'_>, state: &ColumnState<M>) -> bool {
        let used = state.uses.as_ref();
        let remade = matches!(self.name, SetName::Column { .. })
            && used.is_some_and(|used| self.is_of_enum(engine, used.name()));

        !remade && self.name.is_of(engine, table, state)
    }
}

impl<M> ColumnState<M> {
    fn has_sets(&self) -> bool {
        let used = self.uses.as_ref();

        self.bits.is_some() || used.is_some_and(|used| used.form == Form::Set)
    }

    /// Takes the bits of rows that SQL may have put into the column.
    fn take_rows(&mut self, kept: &Kept) {
        if let Some(used) = self.uses.as_mut().filter(|used| used.form == Form::Set) {
            used.kept.extend(kept.clone());
        } else if let Some(bits) = &mut self.bits
            && let DatabaseColumnType::Set(labels) = &self.column.ty
        {
            bits.join(kept, labels.iter().map(String::as_str));
        }
    }
}

impl<M: Clone> Context<M> {
    /// Notes that the SQL `sql`, or SQL that can't be read, may copy the rows of
    /// each table it names, and put any it copied before into them. MySQL keeps
    /// the labels of a set, so there no bits go along.
    pub(super) fn move_rows(&mut self, sql: Option<&str>) {
        let engine = self.engine;

        if engine == Engine::MySql {
            return;
        }

        let reached = self.reached(sql);

        if reached.is_empty() {
            return;
        }

        let gone: Vec<_> = self
            .holders()
            .map(|(schema, table, columns)| (Name::table(schema, table), columns))
            .filter(|(table, _)| reached.contains(&Qualified::from(*table)))
            .flat_map(|(table, columns)| columns.iter().map(move |state| (table, state)))
            .flat_map(|(table, state)| self.gone_from(table, state))
            .collect();

        for own in gone {
            self.carry(own);
        }

        let carried = std::mem::take(&mut self.carried);
        let mut bits = std::mem::take(&mut self.bits);

        for (table, columns) in self.holders_mut() {
            if !reached.contains(&table) {
                continue;
            }

            for state in columns {
                let own = match &state.uses {
                    Some(used) => bits
                        .iter_mut()
                        .find(|own| used.is_set_of(engine, own.ty.ty()))
                        .map(|own| &mut own.bits),
                    None => state.bits.as_mut(),
                };

                if let Some(own) = own {
                    own.copied = true;
                }

                for own in &carried {
                    if own.fits(engine, table.table(), state) {
                        state.take_rows(&own.kept);
                    }
                }
            }
        }

        self.carried = carried;
        self.bits = bits;
    }

    /// The tables of sets that the SQL `sql` names, or that what it uses may
    /// name, or all of them if it can't be read.
    fn reached(&self, sql: Option<&str>) -> Vec<Qualified> {
        let text = sql.map(str::to_ascii_lowercase);

        self.holders()
            .filter(|(.., columns)| columns.iter().any(ColumnState::has_sets))
            .filter(|(_, table, _)| {
                let table = table.to_ascii_lowercase();

                text.as_ref()
                    .is_none_or(|text| text.contains(&table) || self.relays.contains(&table))
            })
            .map(|(schema, table, _)| Name::table(schema, table).into())
            .collect()
    }

    /// The bits that the sets in the column `state` of `table` have from the
    /// enums before theirs, and their own by the names they had.
    fn gone_from(&self, table: Name<'_>, state: &ColumnState<M>) -> Vec<Carried> {
        let used = state.uses.as_ref().filter(|used| used.form == Form::Set);
        let before = used.map(|used| Carried {
            name: SetName::Enum(used.ty.clone()),
            ty: Some(used.ty.clone()),
            kept: used.kept.clone(),
        });
        let former = state
            .former
            .iter()
            .filter(|name| !name.is_of(self.engine, table, state))
            .filter_map(|name| self.sets_of(state, name.clone()));

        before.into_iter().chain(former).collect()
    }

    /// The sets in the column `state`, if it holds any, as those of `name`.
    fn sets_of(&self, state: &ColumnState<M>, name: SetName) -> Option<Carried> {
        Some(Carried {
            name,
            ty: state.uses.as_ref().map(|used| used.ty.clone()),
            kept: self.stored_by(state)?.kept(self.epoch),
        })
    }

    fn carry(&mut self, more: Carried) {
        let known = self
            .carried
            .iter_mut()
            .find(|own| own.name == more.name && own.ty == more.ty);

        match known {
            Some(own) => own.kept.extend(more.kept),
            None if more.kept.labels.is_empty() => {}
            None => self.carried.push(more),
        }
    }

    /// Keeps the bits of the enum `own`, whose name others can have from here
    /// on, if SQL may have copied its sets.
    pub(super) fn leave_enum(&mut self, own: &EnumBits) {
        if own.bits.copied {
            self.carry(Carried {
                name: SetName::Enum(own.ty.clone()),
                ty: Some(own.ty.clone()),
                kept: own.bits.clone().kept(self.epoch),
            });
        }
    }

    /// Keeps the bits of the sets in `column` of `table`, or in all of its
    /// columns, whose name others can have from here on. As long as the sets
    /// stay under another name, SQL can still copy them.
    pub(super) fn leave_columns(&mut self, table: Name<'_>, column: Option<&str>) {
        let engine = self.engine;
        let is_left = |own: Name<'_>, state: &ColumnState<M>| {
            let name = column.unwrap_or(&state.column.name);

            own.is(engine, table) && names::same(engine, Space::Column, &state.column.name, name)
        };
        let gone: Vec<_> = self
            .holders()
            .map(|(schema, table, columns)| (Name::table(schema, table), columns))
            .flat_map(|(own, columns)| columns.iter().filter(move |state| is_left(own, state)))
            .filter(|state| self.stored_by(state).is_some_and(|bits| bits.copied))
            .flat_map(|state| {
                let own = SetName::column(table, &state.column.name);

                state
                    .former
                    .iter()
                    .cloned()
                    .chain([own])
                    .map(move |name| (state, name))
            })
            .filter_map(|(state, name)| self.sets_of(state, name))
            .collect();

        for own in gone {
            self.carry(own);
        }

        for (own, columns) in self.holders_mut() {
            for state in columns {
                if is_left(own.table(), state) {
                    state
                        .former
                        .push(SetName::column(table, &state.column.name));
                }
            }
        }
    }

    /// Notes that the sets of the enum `name` go on without its name, which
    /// others can have from here on, and as those of `to` if they have a new
    /// one.
    pub(super) fn leave_name(&mut self, name: Name<'_>, to: Option<Name<'_>>) {
        let engine = self.engine;
        let renamed: Vec<_> = to
            .into_iter()
            .flat_map(|to| {
                self.carried
                    .iter()
                    .filter(|own| own.is_of_enum(engine, name))
                    .map(move |own| Carried {
                        name: SetName::Enum(to.into()),
                        ty: Some(to.into()),
                        kept: own.kept.clone(),
                    })
            })
            .collect();

        for own in renamed {
            self.carry(own);
        }

        for state in self.columns_mut() {
            let used = state.uses.as_ref();

            if used.is_some_and(|used| used.is_set_of(engine, name)) {
                state.former.push(SetName::Enum(name.into()));
            }
        }
    }

    /// Makes `change`, one of the enum `name`, to the rows that may come back
    /// into sets of it.
    pub(super) fn change_carried(&mut self, name: Name<'_>, change: LabelChange<'_>) {
        let engine = self.engine;

        for own in &mut self.carried {
            if own.is_of_enum(engine, name) {
                own.kept.rename(change);
            }
        }
    }
}
