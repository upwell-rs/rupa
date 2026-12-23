//! Keys, checks and foreign keys, of a column or of a table.

use sqlparser::tokenizer::Token;

use crate::fold::parts::KeyKind;
use crate::fold::sql::change::{NewKey, References, Rule, Timing};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

impl Cursor<'_> {
    /// Whether a constraint of the table comes next, rather than a column.
    pub(super) fn is_table_key(&self) -> bool {
        let exclusion = self.is(&["EXCLUDE"])
            && (self.is(&["EXCLUDE", "USING"]) || self.ahead(1) == Some(&Token::LParen));

        exclusion || self.is_any(&["CONSTRAINT", "PRIMARY", "UNIQUE", "CHECK", "FOREIGN", "NOT"])
    }

    /// A constraint of the table, up to the end.
    pub(super) fn table_key(mut self) -> Read<NewKey> {
        let name = if self.eat(&["CONSTRAINT"]) {
            Some(self.ident()?)
        } else {
            None
        };

        if self.eat(&["NOT", "NULL"]) {
            let columns = vec![self.ident()?];

            self.eat(&["NO", "INHERIT"]);
            self.finish()?;

            return Ok(NewKey {
                columns,
                ..NewKey::new(name, Rule::NotNull)
            });
        }

        let foreign = if self.eat(&["FOREIGN", "KEY"]) {
            Some(self.list(Self::ident)?)
        } else {
            None
        };
        let mut key = self.key(name)?.ok_or(Unread)?;

        self.finish()?;

        match (&key.rule, foreign) {
            (Rule::Foreign(_), Some(columns)) => key.columns = columns,
            (Rule::Foreign(_), None) | (_, Some(_)) => return Err(Unread),
            (Rule::Primary | Rule::Unique, None) if key.columns.is_empty() => return Err(Unread),
            _ => {}
        }

        Ok(key)
    }

    /// A key, a check or the end of a foreign key named `name`, and the
    /// options after it; `None` if something else comes next. A key over
    /// columns of its own has them.
    pub(super) fn key(&mut self, name: Option<String>) -> Read<Option<NewKey>> {
        let rule = if self.eat(&["PRIMARY", "KEY"]) {
            Rule::Primary
        } else if self.eat(&["UNIQUE"]) {
            Rule::Unique
        } else if self.eat(&["CHECK"]) {
            Rule::Check(self.parens()?.rest().to_owned())
        } else if self.eat(&["REFERENCES"]) {
            Rule::Foreign(self.references()?)
        } else if self.eat(&["EXCLUDE"]) {
            return self.exclusion(name).map(Some);
        } else {
            return Ok(None);
        };
        let mut key = NewKey::new(name, rule);

        if matches!(key.rule, Rule::Primary | Rule::Unique) {
            key.timing.nulls_equal = self.nulls_equal();

            if !self.is(&["USING", "INDEX", "TABLESPACE"]) && self.eat(&["USING", "INDEX"]) {
                key.rule = Rule::Index {
                    name: self.ident()?,
                    kind: if key.rule == Rule::Primary {
                        KeyKind::Primary
                    } else {
                        KeyKind::Unique
                    },
                };
            } else if self.peek() == Some(&Token::LParen) {
                key.columns = self.list(Self::ident)?;
            }

            self.index_options(&mut key.included)?;
        }

        self.timing(&mut key.timing)?;

        Ok(Some(key))
    }

    /// Whether two `NULL`s are equal in the key or index.
    pub(super) fn nulls_equal(&mut self) -> bool {
        if self.eat(&["NULLS", "NOT", "DISTINCT"]) {
            return true;
        }

        self.eat(&["NULLS", "DISTINCT"]);

        false
    }

    /// The options of the index of a constraint.
    pub(super) fn index_options(&mut self, included: &mut Vec<String>) -> Read<()> {
        if self.eat(&["INCLUDE"]) {
            *included = self.list(Self::ident)?;
        }

        if self.eat(&["WITH"]) {
            self.parens()?;
        }

        if self.eat(&["USING", "INDEX", "TABLESPACE"]) {
            self.ident()?;
        }

        Ok(())
    }

    /// When a constraint is checked.
    pub(super) fn timing(&mut self, timing: &mut Timing) -> Read<()> {
        loop {
            if self.eat(&["DEFERRABLE"]) {
                timing.deferrable = true;
            } else if self.eat(&["INITIALLY", "DEFERRED"]) {
                timing.deferrable = true;
                timing.deferred = true;
            } else if !(self.eat(&["NOT", "DEFERRABLE"])
                || self.eat(&["INITIALLY", "IMMEDIATE"])
                || self.eat(&["NOT", "VALID"])
                || self.eat(&["NO", "INHERIT"])
                || self.eat(&["NOT", "ENFORCED"])
                || self.eat(&["ENFORCED"]))
            {
                return Ok(());
            }
        }
    }

    /// What follows `REFERENCES`.
    fn references(&mut self) -> Read<References> {
        let table = self.name()?;
        let columns = if self.peek() == Some(&Token::LParen) {
            self.list(Self::ident)?
        } else {
            Vec::new()
        };
        let mut references = References::new(table, columns);

        self.actions(&mut references)?;

        Ok(references)
    }

    /// What follows `EXCLUDE`.
    fn exclusion(&mut self, name: Option<String>) -> Read<NewKey> {
        if self.eat(&["USING"]) {
            self.ident()?;
        }

        let parts = self.index_parts(name.as_deref())?;
        let mut key = NewKey::new(name, Rule::Primary);

        self.index_options(&mut key.included)?;

        let predicate = if self.eat(&["WHERE"]) {
            Some(self.parens()?.rest().to_owned())
        } else {
            None
        };

        key.rule = Rule::Exclusion { parts, predicate };
        self.timing(&mut key.timing)?;

        Ok(key)
    }
}
