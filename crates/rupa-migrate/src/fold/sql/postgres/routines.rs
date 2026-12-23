//! Functions, procedures and aggregates, with what they take.

use sqlparser::tokenizer::Token;

use crate::ObjectKind;
use crate::fold::sql::change::{BaseType, Change};
use crate::fold::sql::cursor::{Cursor, Read, Unread, qualified};
use crate::fold::sql::named::{
    AlterObject, DropObjects, Effect, Existing, Named, NewObject, Parameter, ParameterType,
    RenameObject, Way,
};
use crate::fold::sql::objects::{Kind, Links};

/// The kinds of routines, by the word for each.
const KINDS: [(&str, Kind); 4] = [
    ("FUNCTION", Kind::Object(ObjectKind::Function)),
    ("PROCEDURE", Kind::Object(ObjectKind::Procedure)),
    ("AGGREGATE", Kind::Object(ObjectKind::Aggregate)),
    ("ROUTINE", Kind::Routine),
];

/// What the parentheses after the name of a routine hold.
#[derive(Debug)]
struct Signature {
    parameters: Vec<Parameter>,
    /// What the defaults name.
    links: Links,
}

impl Cursor<'_> {
    /// Passes the word for a kind of routine, if one comes next.
    pub(super) fn routine_kind(&mut self) -> Option<Kind> {
        KINDS
            .into_iter()
            .find(|(word, _)| self.eat(&[word]))
            .map(|(_, kind)| kind)
    }

    /// What follows `CREATE` and the kind of a routine. What a string holds of
    /// its body isn't looked into.
    pub(super) fn create_routine(mut self, kind: Kind, existing: Existing) -> Read<Change> {
        let name = self.name()?;
        let start = self;
        let Signature {
            mut parameters,
            mut links,
        } = self.signature()?;
        let mut gives = Vec::new();

        if kind == Kind::Object(ObjectKind::Aggregate) {
            let definition = if self.is_done() { start } else { self };

            if self.is_done() {
                parameters = start.base_type()?;
            }

            links.loose.extend(definition.words());
        }

        while !self.is_done() {
            if self.eat(&["RETURNS"]) {
                self.returns(&mut gives)?;
            } else if self.is(&["RETURN"]) {
                links.extend(self.links(None), None);

                break;
            } else {
                self.next()?;
            }
        }

        let object = NewObject {
            links,
            gives,
            ..NewObject::new(
                Named {
                    parameters: Some(parameters),
                    ..Named::of(kind, name)
                },
                existing,
            )
        };

        Ok(object.into())
    }

    /// The parameters in the parentheses that open here. An aggregate takes
    /// `*` for none, and those it sorts by after `ORDER BY`. If the last before
    /// that is variadic, the one after it is the same again.
    fn signature(&mut self) -> Read<Signature> {
        let mut inner = self.parens()?;
        let mut signature = Signature {
            parameters: Vec::new(),
            links: Links::new(),
        };

        if inner.peek() == Some(&Token::Mul) {
            return Ok(signature);
        }

        let start = inner.at;

        while !inner.is_done() && !inner.is(&["ORDER", "BY"]) {
            inner.skip_item()?;
        }

        let direct = inner.slice(start, inner.at).items()?;
        let repeated = direct.last().is_some_and(Self::is_variadic);
        let ordered = if inner.eat(&["ORDER", "BY"]) && !repeated {
            inner.items()?
        } else {
            Vec::new()
        };

        for item in direct.into_iter().chain(ordered) {
            signature.add(item);
        }

        Ok(signature)
    }

    /// The type an aggregate takes in the syntax that names it in the
    /// definition.
    fn base_type(mut self) -> Read<Vec<Parameter>> {
        for mut item in self.parens()?.items()? {
            if item.eat(&["BASETYPE"]) {
                item.eat_token(&Token::Eq);

                if item
                    .string()
                    .is_ok_and(|text| text.eq_ignore_ascii_case("any"))
                {
                    return Ok(Vec::new());
                }

                return Ok(vec![Parameter {
                    way: Way::In,
                    ty: item.parameter_type().unwrap_or(ParameterType::Unknown),
                }]);
            }
        }

        Err(Unread)
    }

    /// Every name up to the end, each of which may be a function's or a type's.
    pub(super) fn words(mut self) -> Vec<String> {
        let mut words = Vec::new();

        while !self.is_done() {
            let mut word = self;

            words.extend(word.ident());
            self.at += 1;
        }

        words
    }

    /// The type of a parameter, or of a column with `%TYPE`.
    fn parameter_type(&mut self) -> Read<ParameterType> {
        let mut copied = *self;

        self.eat(&["SETOF"]);

        if let Ok(mut parts) = copied.dotted()
            && copied.eat_token(&Token::Mod)
        {
            copied.expect(&["TYPE"])?;

            let column = parts.pop().ok_or(Unread)?;
            let table = parts.pop().ok_or(Unread)?;

            *self = copied;

            return Ok(ParameterType::Column {
                table: qualified(parts.pop(), table),
                column,
            });
        }

        let mut ty = self.data_type()?;

        if let BaseType::Named { name, .. } = &mut ty.base
            && name.schema.as_deref() == Some("pg_catalog")
        {
            name.schema = None;
        }

        Ok(ParameterType::Type(ty))
    }

    /// What follows `RETURNS`: a type, or the columns of a table.
    fn returns(&mut self, gives: &mut Vec<ParameterType>) -> Read<()> {
        if !self.eat(&["TABLE"]) {
            let start = *self;

            self.eat(&["SETOF"]);

            let ty = self.parameter_type();

            if ty.is_err() {
                self.at = start.at + 1;
            }

            gives.push(ty.unwrap_or(ParameterType::Unknown));

            return Ok(());
        }

        for mut item in self.parens()?.items()? {
            item.ident()?;
            gives.push(item.parameter_type().unwrap_or(ParameterType::Unknown));
        }

        Ok(())
    }

    /// The name of a routine, with what it takes if that follows.
    fn routine(&mut self, kind: Kind) -> Read<Named> {
        let name = self.name()?;
        let parameters = if self.peek() == Some(&Token::LParen) {
            Some(self.signature()?.parameters)
        } else {
            None
        };

        Ok(Named {
            parameters,
            ..Named::of(kind, name)
        })
    }

    /// What follows `ALTER` and the kind of a routine.
    pub(super) fn alter_routine(mut self, kind: Kind) -> Read<Change> {
        let object = self.routine(kind)?;

        self.alter_object(object, false)
    }

    /// What follows `ALTER` and the name of `object`, of which only a new name
    /// or schema matters, and what may take it along.
    pub(super) fn alter_object(mut self, object: Named, if_exists: bool) -> Read<Change> {
        if let Some(to) = self.new_name()? {
            return Ok(Change::RenameObject(RenameObject {
                object,
                to,
                if_exists,
            }));
        }

        let effect = if self.is(&["DEPENDS"]) || self.is(&["NO", "DEPENDS"]) {
            Effect::Uncertain
        } else {
            Effect::None
        };

        Ok(Change::AlterObject(AlterObject {
            object,
            if_exists,
            effect,
        }))
    }

    /// What follows `DROP` and the kind of a routine.
    pub(super) fn drop_routines(mut self, kind: Kind) -> Read<Change> {
        let if_exists = self.eat(&["IF", "EXISTS"]);
        let mut objects = vec![self.routine(kind)?];

        while self.eat_token(&Token::Comma) {
            objects.push(self.routine(kind)?);
        }

        let drops = self.cascade();

        self.finish()?;

        Ok(Change::DropObjects(DropObjects {
            objects,
            if_exists,
            drops,
        }))
    }
}

impl Signature {
    /// Adds the parameter `item`: `[mode] [name] type [DEFAULT value]`.
    fn add(&mut self, mut item: Cursor<'_>) {
        let way = item.way();
        let named = item;
        let ends = |own: &Cursor<'_>| {
            own.is_done() || own.is(&["DEFAULT"]) || own.peek() == Some(&Token::Eq)
        };
        let mut ty = item.parameter_type().ok().filter(|_| ends(&item));
        let mut way = way;

        if ty.is_none() {
            item = named;

            let passed = item.ident().is_ok();

            if item.is_any(&["IN", "OUT", "INOUT", "VARIADIC"]) {
                way = item.way();
            }

            ty = item.parameter_type().ok().filter(|_| passed && ends(&item));
        }

        if ty.is_some() && !item.is_done() {
            item.at += 1;
            self.links.extend(item.links(None), None);
        }

        self.parameters.push(Parameter {
            way,
            ty: ty.unwrap_or(ParameterType::Unknown),
        });
    }
}

impl Cursor<'_> {
    /// Whether the parameter that comes next is variadic, with its name before
    /// or after that word.
    fn is_variadic(&self) -> bool {
        let mut named = *self;

        self.is(&["VARIADIC"]) || (named.ident().is_ok() && named.is(&["VARIADIC"]))
    }

    /// Which way a parameter goes, as the word before it says.
    fn way(&mut self) -> Way {
        if self.eat(&["IN", "OUT"]) || !self.eat(&["OUT"]) {
            self.eat_any(&["IN", "INOUT", "VARIADIC"]);

            Way::In
        } else {
            Way::Out
        }
    }
}
