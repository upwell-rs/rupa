//! What uses a type or a function, so that PostgreSQL refuses to drop it.
//!
//! Only what certainly does is told: an expression with a cast to the type,
//! and a call without arguments of a function that has no other of its name.
//! Which function a call with arguments means depends on their types, so
//! those are left to the database.

use rupa_sql::script::{Grammar, Token};

use crate::fold::expression::{name, significant};
use crate::fold::names::{Name, Qualified};
use crate::fold::parts::Value;
use crate::fold::sql::objects::Key;
use crate::fold::sql::postgres;
use crate::fold::{Context, FoldErrorKind, SchemaObject};
use crate::{Engine, ObjectKind};

impl<M: Clone> Context<M> {
    /// What certainly takes, gives or casts to the type `ty`, on PostgreSQL.
    pub(in crate::fold) fn writes_type(&self, ty: &Qualified) -> Option<SchemaObject> {
        if self.engine != Engine::Postgres {
            return None;
        }

        let signature = self
            .reader
            .objects
            .living
            .iter()
            .filter(|own| own.made.certain(self.epoch))
            .find(|own| own.links.uses_type(&own.key, ty.ty()))
            .map(|own| own.key.object());

        signature.or_else(|| {
            (!self.was_renamed(&ty.name))
                .then(|| self.certain_user(|text| casts_to(text, ty.ty())))
                .flatten()
        })
    }

    /// Refuses to drop the routine `key` while a trigger or an expression
    /// certainly calls it.
    pub(super) fn unused(&self, key: &Key) -> Result<(), FoldErrorKind<M>> {
        if !key.is(ObjectKind::Function) || !key.takes_nothing() || !self.is_certain(key) {
            return Ok(());
        }

        let trigger = self
            .reader
            .objects
            .living
            .iter()
            .filter(|own| own.made.certain(self.epoch))
            .find(|own| own.links.runs(key))
            .map(|own| own.key.object());
        let user = trigger.or_else(|| {
            self.is_plain(key)
                .then(|| self.certain_user(|text| calls_bare(text, key.name.table())))
                .flatten()
        });

        match user {
            Some(user) => Err(FoldErrorKind::InUse {
                object: key.object(),
                user,
            }),
            None => Ok(()),
        }
    }

    /// What the first certain default, computed value, check or index
    /// expression that `uses` picks is of.
    fn certain_user(&self, uses: impl Fn(&str) -> bool) -> Option<SchemaObject> {
        let epoch = self.epoch;

        self.tables.iter().find_map(|table| {
            let column = || {
                table
                    .columns
                    .iter()
                    .filter(|own| own.made.certain(epoch) && own.value != Value::Sequence)
                    .find(|own| own.value.text().is_some_and(&uses))
                    .map(|own| SchemaObject::Column {
                        table: table.name.clone(),
                        column: own.column.name.clone(),
                    })
            };
            let check = || {
                table
                    .constraints
                    .iter()
                    .filter(|own| own.made.certain(epoch))
                    .find(|own| own.text.as_deref().is_some_and(&uses))
                    .map(|own| match &own.name {
                        Some(name) => SchemaObject::Constraint {
                            table: table.name.clone(),
                            name: name.clone(),
                        },
                        None => SchemaObject::Table {
                            schema: table.schema.clone(),
                            name: table.name.clone(),
                        },
                    })
            };
            let index = || {
                table
                    .indexes
                    .iter()
                    .filter(|own| own.made.certain(epoch))
                    .find(|own| own.expressions().any(&uses))
                    .map(|own| SchemaObject::Index {
                        table: table.name.clone(),
                        name: own.index.name.clone(),
                    })
            };

            column().or_else(check).or_else(index)
        })
    }

    fn is_certain(&self, key: &Key) -> bool {
        self.reader
            .objects
            .living
            .iter()
            .any(|own| own.key == *key && own.made.certain(self.epoch))
    }

    /// Whether a call by the name of `key` can only mean it: no other has or
    /// had its name, nor has a function of PostgreSQL.
    fn is_plain(&self, key: &Key) -> bool {
        let name = key.name.name.as_str();
        let own = self.reader.objects.routines().filter(|own| *own == name);
        let built_in = key.name.schema.is_none() && postgres::is_bare_call(name);

        own.count() == 1 && !self.was_renamed(name) && !built_in
    }

    /// Whether something was called `name` or got that name later, so that an
    /// expression with it may mean another thing.
    fn was_renamed(&self, name: &str) -> bool {
        self.reader
            .former
            .iter()
            .any(|own| own.name == name || own.now == name)
    }
}

/// Whether the name `name`, and nothing more, ends at the token `at`.
fn is_name(tokens: &[Token<'_>], at: usize, wanted: Name<'_>) -> Option<usize> {
    let is = |at: usize, wanted: &str| {
        tokens
            .get(at)
            .and_then(name)
            .is_some_and(|own| own == wanted)
    };
    let dot = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map(Token::text) == Some(".");

    if !is(at, wanted.name) || dot(Some(at + 1)) {
        return None;
    }

    match wanted.schema {
        Some(schema) => {
            let start = at.checked_sub(2)?;

            (dot(at.checked_sub(1)) && is(start, schema) && !dot(start.checked_sub(1)))
                .then_some(start)
        }
        None => (!dot(at.checked_sub(1))).then_some(at),
    }
}

/// Whether the expression `text` has `::` and the type `ty`.
fn casts_to(text: &str, ty: Name<'_>) -> bool {
    let tokens = significant(text, Grammar::Postgres);
    let colon = |at: Option<usize>| at.and_then(|at| tokens.get(at)).map(Token::text) == Some(":");

    (0..tokens.len())
        .filter_map(|at| is_name(&tokens, at, ty))
        .any(|start| colon(start.checked_sub(1)) && colon(start.checked_sub(2)))
}

/// Whether the expression `text` calls `function` without arguments.
fn calls_bare(text: &str, function: Name<'_>) -> bool {
    let tokens = significant(text, Grammar::Postgres);
    let is = |at: usize, wanted: &str| tokens.get(at).map(Token::text) == Some(wanted);

    (0..tokens.len())
        .filter(|&at| is(at + 1, "(") && is(at + 2, ")"))
        .any(|at| is_name(&tokens, at, function).is_some())
}
