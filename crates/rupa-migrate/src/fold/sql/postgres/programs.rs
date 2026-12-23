//! Statements on views, sequences, schemas and extensions.

use crate::ObjectKind;
use crate::fold::sql::change::{Change, NewName};
use crate::fold::sql::cursor::{Cursor, Read, Unread, qualified};
use crate::fold::sql::lifetime::Lifetime;
use crate::fold::sql::named::{
    AlterObject, DropObjects, Effect, Existing, Named, NewObject, Owner, RenameObject,
};
use crate::fold::sql::objects::Links;

/// The names a session has for a role, which don't tell which it is.
const ROLES: [&str; 3] = ["CURRENT_ROLE", "CURRENT_USER", "SESSION_USER"];

impl Cursor<'_> {
    /// What follows `CREATE` and the kind of a view. Only a materialized view
    /// runs its query.
    pub(super) fn create_view(
        mut self,
        kind: ObjectKind,
        lifetime: Lifetime,
        replaced: bool,
    ) -> Read<Change> {
        let kept = self.eat(&["IF", "NOT", "EXISTS"]);
        let name = self.name()?;
        let own = name.name.clone();
        let named = Named::new(kind, lifetime.placed(name));
        let mut object = NewObject::new(named, Existing::of(replaced, kept));

        if kind == ObjectKind::MaterializedView {
            object.called = self.called_after_as()?;
        }

        object.links = self.view_links(&own);

        Ok(object.into())
    }

    /// What the query after `AS` names, up to the clause that ends a view.
    fn view_links(mut self, own: &str) -> Links {
        for end in [
            &["WITH", "NO", "DATA"][..],
            &["WITH", "DATA"],
            &["WITH", "CHECK", "OPTION"],
            &["WITH", "LOCAL", "CHECK", "OPTION"],
            &["WITH", "CASCADED", "CHECK", "OPTION"],
        ] {
            if self.ends(end) {
                self.end -= end.len();
            }
        }

        while !self.is_done() && !self.eat(&["AS"]) {
            if self.skip_item().is_err() {
                break;
            }
        }

        self.links(Some(own))
    }

    /// What follows `CREATE SEQUENCE`.
    pub(super) fn create_sequence(mut self, lifetime: Lifetime) -> Read<Change> {
        let kept = self.eat(&["IF", "NOT", "EXISTS"]);
        let name = lifetime.placed(self.name()?);
        let owner = self.owner()?.flatten();
        let object = NewObject {
            owner,
            ..NewObject::new(
                Named::new(ObjectKind::Sequence, name),
                Existing::of(false, kept),
            )
        };

        Ok(object.into())
    }

    /// The column after `OWNED BY`, if a clause up to the end says so: `None`
    /// within for `NONE`.
    fn owner(mut self) -> Read<Option<Option<Owner>>> {
        while !self.is_done() {
            if !self.eat(&["OWNED", "BY"]) {
                self.next()?;

                continue;
            }

            let mut parts = self.dotted()?;
            let column = parts.pop().ok_or(Unread)?;
            let Some(table) = parts.pop() else {
                return Ok(Some(None));
            };

            return Ok(Some(Some(Owner {
                table: qualified(parts.pop(), table),
                column,
            })));
        }

        Ok(None)
    }

    /// What follows `ALTER` and the kind of a view or sequence.
    pub(super) fn alter_relation(mut self, kind: ObjectKind) -> Read<Change> {
        let if_exists = self.eat(&["IF", "EXISTS"]);

        if self.is(&["ALL", "IN"]) {
            return Ok(Change::Nothing);
        }

        let object = Named::new(kind, self.name()?);
        let owner = if kind == ObjectKind::Sequence {
            self.owner()?
        } else {
            None
        };

        match owner {
            Some(owner) => Ok(Change::AlterObject(AlterObject {
                object,
                if_exists,
                effect: Effect::Owned(owner),
            })),
            None => self.alter_object(object, if_exists),
        }
    }

    /// What follows `DROP` and the kind of something whose name is all there
    /// is to it.
    pub(super) fn drop_objects(self, kind: ObjectKind) -> Read<Change> {
        let dropped = self.drop()?;

        Ok(Change::DropObjects(DropObjects {
            objects: dropped
                .names
                .into_iter()
                .map(|name| Named::new(kind, name))
                .collect(),
            if_exists: dropped.if_exists,
            drops: dropped.drops,
        }))
    }

    /// What follows `CREATE SCHEMA`. One with a table or another object in it
    /// isn't read, nor is one with the name of whoever runs the statement.
    pub(super) fn create_schema(mut self) -> Read<Change> {
        let kept = self.eat(&["IF", "NOT", "EXISTS"]);
        let given = if self.is(&["AUTHORIZATION"]) {
            None
        } else {
            Some(self.ident()?)
        };
        let mut role = None;

        if self.eat(&["AUTHORIZATION"]) {
            let session = self.is_any(&ROLES);
            let named = self.ident()?;

            role = (!session).then_some(named);
        }

        self.finish()?;

        let name = given.or(role).ok_or(Unread)?;
        let named = Named::new(ObjectKind::Schema, qualified(None, name));

        Ok(NewObject::new(named, Existing::of(false, kept)).into())
    }

    /// What follows `ALTER SCHEMA`.
    pub(super) fn alter_schema(mut self) -> Read<Change> {
        let object = Named::new(ObjectKind::Schema, qualified(None, self.ident()?));

        Ok(match self.new_name()? {
            Some(NewName::Schema(_)) => return Err(Unread),
            Some(to) => Change::RenameObject(RenameObject {
                object,
                to,
                if_exists: false,
            }),
            None => Change::AlterObject(AlterObject {
                object,
                if_exists: false,
                effect: Effect::None,
            }),
        })
    }

    /// What `CREATE` makes from `LANGUAGE` on. Without a function to handle it
    /// that is the extension of its name.
    pub(super) fn create_language(mut self, existing: Existing) -> Read<Change> {
        let words = self.words();

        self.expect(&["LANGUAGE"])?;

        let named = Named::new(ObjectKind::Extension, qualified(None, self.ident()?));

        Ok(if self.is_done() {
            NewObject::new(named, existing).into()
        } else {
            Change::CreateResting(words)
        })
    }

    /// What follows `CREATE EXTENSION`. `CASCADE` makes others too, which it
    /// doesn't name.
    pub(super) fn create_extension(mut self) -> Read<Change> {
        let kept = self.eat(&["IF", "NOT", "EXISTS"]);
        let named = Named::new(ObjectKind::Extension, qualified(None, self.ident()?));
        let mut object = NewObject::new(named, Existing::of(false, kept));

        while !self.is_done() {
            if self.eat(&["SCHEMA"]) {
                object.links.home = Some(self.ident()?);
            } else {
                self.next()?;
            }
        }

        Ok(object.into())
    }

    /// What follows `ALTER EXTENSION`. What it takes in or gives up isn't
    /// read.
    pub(super) fn alter_extension(mut self) -> Read<Change> {
        let object = Named::new(ObjectKind::Extension, qualified(None, self.ident()?));
        let home = if self.eat(&["SET", "SCHEMA"]) {
            Some(self.ident()?)
        } else {
            None
        };

        if self.is_any(&["ADD", "DROP"]) {
            return Err(Unread);
        }

        Ok(Change::AlterObject(AlterObject {
            object,
            if_exists: false,
            effect: Effect::Extended(home),
        }))
    }

    /// What follows `DROP EXTENSION`. With `CASCADE` whatever uses something
    /// of it goes along, which isn't known.
    pub(super) fn drop_extension(self) -> Read<Change> {
        if self.ends(&["CASCADE"]) {
            return Err(Unread);
        }

        self.drop_objects(ObjectKind::Extension)
    }
}
