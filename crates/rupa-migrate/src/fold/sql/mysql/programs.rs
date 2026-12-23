//! Views, programs, and what else a schema doesn't hold: accounts and
//! databases.

use super::read::change;
use super::tokens::{ident, object_name};
use crate::ObjectKind;
use crate::fold::sql::change::{Change, NewName};
use crate::fold::sql::cursor::{Cursor, Read, Unread};
use crate::fold::sql::named::{
    AlterObject, DropObjects, Effect, Existing, Named, NewObject, RenameObject,
};
use crate::fold::sql::objects::Kind;
use crate::fold::sql::schedule::{After, Runs, Schedule};
use crate::fold::types::Drops;
use sqlparser::tokenizer::Token;

/// What isn't listed, by the first word of its kind. None of it goes along
/// with something of a table, or changes one.
const OTHER_KINDS: [&str; 10] = [
    "DATABASE",
    "INSTANCE",
    "LOGFILE",
    "RESOURCE",
    "ROLE",
    "SCHEMA",
    "SERVER",
    "SPATIAL",
    "TABLESPACE",
    "USER",
];

/// The kinds that are listed, by the word for each.
const KINDS: [(&str, ObjectKind); 5] = [
    ("VIEW", ObjectKind::View),
    ("FUNCTION", ObjectKind::Function),
    ("PROCEDURE", ObjectKind::Procedure),
    ("TRIGGER", ObjectKind::Trigger),
    ("EVENT", ObjectKind::Event),
];

/// What follows `CREATE` for what isn't a table or an index.
pub(super) fn create_program(mut cursor: Cursor<'_>) -> Read<Change> {
    let replaced = cursor.eat(&["OR", "REPLACE"]);

    pass_attributes(&mut cursor)?;

    if is_loadable(cursor) {
        return create_loadable(cursor);
    }

    let Some(kind) = kind(&mut cursor) else {
        return other(cursor);
    };
    let kept = cursor.eat(&["IF", "NOT", "EXISTS"]);
    let name = object_name(&mut cursor)?;
    let mut object = NewObject::new(Named::new(kind, name), Existing::of(replaced, kept));

    match kind {
        ObjectKind::Trigger => {
            while !cursor.eat(&["ON"]) {
                cursor.next()?;
            }

            object.named.on = Some(object_name(&mut cursor)?);
        }
        ObjectKind::Event => object.schedule = clauses(cursor)?.schedule,
        _ => {}
    }

    Ok(object.into())
}

/// What follows `ALTER` for what isn't a table.
pub(super) fn alter_program(mut cursor: Cursor<'_>) -> Read<Change> {
    pass_attributes(&mut cursor)?;

    let Some(kind) = kind(&mut cursor) else {
        return other(cursor);
    };
    let object = Named::new(kind, object_name(&mut cursor)?);
    let Clauses { schedule, to } = if kind == ObjectKind::Event {
        clauses(cursor)?
    } else {
        Clauses::default()
    };

    Ok(match to {
        Some(to) if schedule == Schedule::default() => Change::RenameObject(RenameObject {
            object,
            to,
            if_exists: false,
        }),
        to => Change::AlterObject(AlterObject {
            object,
            if_exists: false,
            effect: if kind == ObjectKind::Event {
                Effect::Scheduled(schedule, to)
            } else {
                Effect::None
            },
        }),
    })
}

/// What follows `DROP` for what isn't a table or index. A database goes with
/// its tables, and may be the migrations' own.
pub(super) fn drop_program(mut cursor: Cursor<'_>) -> Read<Change> {
    if cursor.is_any(&["DATABASE", "SCHEMA"]) {
        return Err(Unread);
    }

    let Some(kind) = kind(&mut cursor) else {
        return other(cursor);
    };
    let if_exists = cursor.eat(&["IF", "EXISTS"]);
    let mut objects = vec![Named::new(kind, object_name(&mut cursor)?)];

    while cursor.eat_token(&Token::Comma) {
        objects.push(Named::new(kind, object_name(&mut cursor)?));
    }

    cursor.eat_any(&["CASCADE", "RESTRICT"]);
    cursor.finish()?;

    Ok(Change::DropObjects(DropObjects {
        objects,
        if_exists,
        drops: Drops::Alone,
    }))
}

/// Passes the word for a kind that is listed, if one comes next.
fn kind(cursor: &mut Cursor<'_>) -> Option<ObjectKind> {
    KINDS
        .into_iter()
        .find(|(word, _)| cursor.eat(&[word]))
        .map(|(_, kind)| kind)
}

/// Something of [`OTHER_KINDS`].
fn other(cursor: Cursor<'_>) -> Read<Change> {
    if cursor.is_any(&OTHER_KINDS) {
        Ok(Change::Nothing)
    } else {
        Err(Unread)
    }
}

/// What follows `CREATE` for a function of a library.
fn create_loadable(mut cursor: Cursor<'_>) -> Read<Change> {
    cursor.eat(&["AGGREGATE"]);
    cursor.expect(&["FUNCTION"])?;

    let kept = cursor.eat(&["IF", "NOT", "EXISTS"]);
    let named = Named::of(Kind::Loadable, object_name(&mut cursor)?);

    Ok(NewObject::new(named, Existing::of(false, kept)).into())
}

/// Whether what follows `CREATE` is a function of a library, which belongs to
/// the server and no schema.
fn is_loadable(cursor: Cursor<'_>) -> bool {
    let mut rest = cursor;

    if cursor.is(&["AGGREGATE"]) {
        return true;
    }

    while !rest.is_done() && !rest.is(&["SONAME"]) {
        rest.at += 1;
    }

    cursor.is(&["FUNCTION"]) && rest.end - rest.at == 2
}

/// Passes what may stand between `CREATE` and the kind of what it creates: who
/// it runs as, and how.
fn pass_attributes(cursor: &mut Cursor<'_>) -> Read<()> {
    if cursor.is_any(&["ALGORITHM", "DEFINER", "SQL"]) {
        while !KINDS.iter().any(|(word, _)| cursor.is(&[word])) {
            cursor.next()?;
        }
    }

    Ok(())
}

/// What an event says beside its statement.
#[derive(Debug, Default)]
struct Clauses {
    schedule: Schedule,
    to: Option<NewName>,
}

/// The clauses after the name of an event. The server runs its statement on
/// its own, so that may change no schema.
fn clauses(mut cursor: Cursor<'_>) -> Read<Clauses> {
    let mut read = Clauses::default();

    while !cursor.is_done() && !cursor.eat(&["DO"]) {
        if cursor.eat(&["RENAME", "TO"]) {
            read.to = Some(NewName::Name(ident(&mut cursor)?));
        } else if cursor.eat(&["ON", "COMPLETION", "PRESERVE"]) {
            read.schedule.after = Some(After::Stays);
        } else if cursor.eat(&["ON", "COMPLETION", "NOT", "PRESERVE"]) {
            read.schedule.after = Some(After::Goes);
        } else if cursor.eat(&["ON", "SCHEDULE"]) {
            read.schedule.runs = Some(Runs::Forever);
        } else {
            if cursor.is_any(&["AT", "ENDS"]) {
                read.schedule.runs = Some(Runs::Until);
            }

            cursor.skip_item()?;
        }
    }

    if !cursor.is_done() && change(cursor)? != Change::Nothing {
        return Err(Unread);
    }

    Ok(read)
}
