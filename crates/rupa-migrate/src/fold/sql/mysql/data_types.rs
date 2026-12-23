//! Types as `COLUMN_TYPE` spells them.

use sqlparser::tokenizer::Token;

use super::tokens::{is, value};
use crate::fold::sql::change::{BaseType, DataType};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// The most bytes of each type that holds long text or bytes: the start of its
/// name before `text` or `blob`.
const SIZES: [(&str, u64); 4] = [
    ("tiny", 255),
    ("", 65_535),
    ("medium", 16_777_215),
    ("long", 4_294_967_295),
];

/// The most bytes a character takes.
const CHARACTER_BYTES: u64 = 4;

/// The digits a `FLOAT` may have before it is a `DOUBLE`.
const FLOAT_DIGITS: u64 = 24;

/// The types that take no arguments, and those spelled as they are.
const PLAIN: [&str; 17] = [
    "date",
    "json",
    "tinytext",
    "mediumtext",
    "longtext",
    "tinyblob",
    "mediumblob",
    "longblob",
    "geometry",
    "point",
    "linestring",
    "polygon",
    "multipoint",
    "multilinestring",
    "multipolygon",
    "geomcollection",
    "year",
];

/// What the type of a column says.
pub(super) struct Declared {
    pub(super) ty: DataType,
    /// Whether it is `SERIAL`, a counter of its own.
    pub(super) serial: bool,
}

/// The type at `cursor`, with its sign and character set.
pub(super) fn data_type(cursor: &mut Cursor<'_>) -> Read<Declared> {
    let word = cursor.word_ahead(0).ok_or(Unread)?.to_ascii_lowercase();

    cursor.next()?;

    if word == "serial" {
        return Ok(Declared {
            ty: built_in("bigint unsigned".to_owned()),
            serial: true,
        });
    }

    let spelled = match word.as_str() {
        "bool" | "boolean" => "tinyint(1)".to_owned(),
        "enum" | "set" => {
            let spelled = labelled(cursor, &word)?;

            characters(cursor, spelled)?
        }
        "decimal" | "dec" | "numeric" | "fixed" => {
            let digits = arguments(cursor)?;
            let (precision, scale) = match digits.as_slice() {
                [] | [0] | [0, 0] => (10, 0),
                [precision] => (*precision, 0),
                [precision, scale] => (*precision, *scale),
                _ => return Err(Unread),
            };

            format!("decimal({precision},{scale}){}", sign(cursor).suffix())
        }
        "float" | "float4" | "double" | "float8" | "real" => floating(cursor, &word)?,
        "bit" => format!("bit({})", length(cursor)?.unwrap_or(1)),
        "time" | "datetime" | "timestamp" => match length(cursor)? {
            None | Some(0) => word,
            Some(digits) => format!("{word}({digits})"),
        },
        "binary" => format!("binary({})", length(cursor)?.unwrap_or(1)),
        "varbinary" => format!("varbinary({})", length(cursor)?.ok_or(Unread)?),
        "blob" => match length(cursor)? {
            Some(bytes) => sized(bytes, "blob")?,
            None => word,
        },
        "geometrycollection" => "geomcollection".to_owned(),
        plain if PLAIN.contains(&plain) => {
            arguments(cursor)?;

            if plain.ends_with("text") {
                characters(cursor, word)?
            } else {
                word
            }
        }
        _ => match integer(&word) {
            Some(integer) => whole(cursor, integer)?,
            None => written(cursor, &word)?,
        },
    };

    Ok(Declared {
        ty: built_in(spelled),
        serial: false,
    })
}

const fn built_in(spelled: String) -> DataType {
    DataType {
        base: BaseType::BuiltIn(spelled),
        array: false,
    }
}

/// The integer type `word` names, and its width with `ZEROFILL`.
fn integer(word: &str) -> Option<(&'static str, u32)> {
    Some(match word {
        "tinyint" | "int1" => ("tinyint", 3),
        "smallint" | "int2" => ("smallint", 5),
        "mediumint" | "int3" | "middleint" => ("mediumint", 8),
        "int" | "integer" | "int4" => ("int", 10),
        "bigint" | "int8" => ("bigint", 20),
        _ => return None,
    })
}

/// The integer type `name`, which `width` digits fill. The server forgets the
/// width it is written with, unless zeros fill it, or it makes a truth value.
fn whole(cursor: &mut Cursor<'_>, (name, width): (&str, u32)) -> Read<String> {
    let given = length(cursor)?.filter(|given| *given > 0);
    let sign = sign(cursor);

    Ok(match (sign, given) {
        (Sign::Filled, given) => format!(
            "{name}({}){}",
            given.unwrap_or_else(|| width.into()),
            sign.suffix()
        ),
        (Sign::Signed, Some(1)) if name == "tinyint" => "tinyint(1)".to_owned(),
        _ => format!("{name}{}", sign.suffix()),
    })
}

/// The type `word` of numbers that aren't exact.
fn floating(cursor: &mut Cursor<'_>, word: &str) -> Read<String> {
    if word == "double" {
        cursor.eat(&["PRECISION"]);
    }

    let digits = arguments(cursor)?;
    let single = word.starts_with("float") && word != "float8";
    let name = match digits.as_slice() {
        [digits] if single && *digits > FLOAT_DIGITS => "double",
        [_] if !single => return Err(Unread),
        _ if single => "float",
        _ => "double",
    };
    let arguments = match digits.as_slice() {
        [precision, scale] => format!("({precision},{scale})"),
        [] | [_] => String::new(),
        _ => return Err(Unread),
    };

    Ok(format!("{name}{arguments}{}", sign(cursor).suffix()))
}

/// The type `word` of text, under any of its names.
fn written(cursor: &mut Cursor<'_>, word: &str) -> Read<String> {
    let varying = |cursor: &mut Cursor<'_>| cursor.eat(&["VARYING"]);
    let varies = match word {
        "char" | "character" | "nchar" => {
            varying(cursor) || (word == "nchar" && cursor.eat_any(&["VARCHAR", "VARCHARACTER"]))
        }
        "varchar" | "varcharacter" | "nvarchar" => true,
        "national" => {
            if cursor.eat_any(&["CHAR", "CHARACTER"]) {
                varying(cursor)
            } else if cursor.eat_any(&["VARCHAR", "VARCHARACTER"]) {
                true
            } else {
                return Err(Unread);
            }
        }
        "text" => {
            let spelled = match length(cursor)? {
                Some(length) => {
                    let fewest = sized(length, "text")?;

                    if fewest != sized(length * CHARACTER_BYTES, "text")? {
                        return Err(Unread);
                    }

                    fewest
                }
                None => word.to_owned(),
            };

            return characters(cursor, spelled);
        }
        "long" => {
            if cursor.eat(&["VARBINARY"]) {
                return Ok("mediumblob".to_owned());
            }

            cursor.eat_any(&["VARCHAR", "VARCHARACTER"]);
            varying(cursor);

            return characters(cursor, "mediumtext".to_owned());
        }
        _ => return Err(Unread),
    };
    let spelled = if varies {
        format!("varchar({})", length(cursor)?.ok_or(Unread)?)
    } else {
        format!("char({})", length(cursor)?.unwrap_or(1))
    };

    characters(cursor, spelled)
}

/// The smallest type of `kind` that holds `bytes` bytes.
fn sized(bytes: u64, kind: &str) -> Read<String> {
    SIZES
        .iter()
        .find(|(_, most)| bytes <= *most)
        .map(|(size, _)| format!("{size}{kind}"))
        .ok_or(Unread)
}

/// Passes the character set of the type of text `spelled`, which in the set of
/// bytes is another.
fn characters(cursor: &mut Cursor<'_>, spelled: String) -> Read<String> {
    let mut bytes = false;

    loop {
        if cursor.eat(&["CHARACTER", "SET"]) || cursor.eat(&["CHARSET"]) {
            bytes = is(value(cursor)?, "binary");
        } else if cursor.eat(&["BYTE"]) {
            bytes = true;
        } else if !cursor.eat_any(&["ASCII", "UNICODE", "BINARY"]) {
            break;
        }
    }

    if !bytes || spelled.starts_with("enum") || spelled.starts_with("set") {
        return Ok(spelled);
    }

    Ok(match spelled.strip_suffix("text") {
        Some(size) => format!("{size}blob"),
        None => spelled.replace("char", "binary"),
    })
}

/// The labels of an enum or set, spelled as the server does.
fn labelled(cursor: &mut Cursor<'_>, kind: &str) -> Read<String> {
    let labels = cursor
        .parens()?
        .items()?
        .into_iter()
        .map(|mut item| {
            let label = match item.next()? {
                Token::SingleQuotedString(label) | Token::DoubleQuotedString(label) => label,
                _ => return Err(Unread),
            };

            item.finish()?;

            Ok(format!("'{}'", escaped(label.trim_end_matches(' '))))
        })
        .collect::<Read<Vec<_>>>()?;

    if labels.is_empty() {
        return Err(Unread);
    }

    Ok(format!("{kind}({})", labels.join(",")))
}

/// `label` as the server writes it between quotes.
fn escaped(label: &str) -> String {
    let mut out = String::with_capacity(label.len());

    for c in label.chars() {
        match c {
            '\'' => out.push_str("''"),
            '\\' => out.push_str(r"\\"),
            '\n' => out.push_str(r"\n"),
            '\r' => out.push_str(r"\r"),
            '\0' => out.push_str(r"\0"),
            _ => out.push(c),
        }
    }

    out
}

/// Which numbers a type holds.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Sign {
    Signed,
    Unsigned,
    /// `ZEROFILL`, which is unsigned too.
    Filled,
}

impl Sign {
    /// What it adds to the name of the type.
    const fn suffix(self) -> &'static str {
        match self {
            Self::Signed => "",
            Self::Unsigned => " unsigned",
            Self::Filled => " unsigned zerofill",
        }
    }
}

fn sign(cursor: &mut Cursor<'_>) -> Sign {
    let mut sign = Sign::Signed;

    loop {
        if cursor.eat(&["ZEROFILL"]) {
            sign = Sign::Filled;
        } else if cursor.eat(&["UNSIGNED"]) {
            if sign == Sign::Signed {
                sign = Sign::Unsigned;
            }
        } else if !cursor.eat(&["SIGNED"]) {
            return sign;
        }
    }
}

/// The one number in parentheses after a type, if there is one.
fn length(cursor: &mut Cursor<'_>) -> Read<Option<u64>> {
    match arguments(cursor)?.as_slice() {
        [] => Ok(None),
        [length] => Ok(Some(*length)),
        _ => Err(Unread),
    }
}

/// The numbers in parentheses after a type.
fn arguments(cursor: &mut Cursor<'_>) -> Read<Vec<u64>> {
    if cursor.peek() != Some(&Token::LParen) {
        return Ok(Vec::new());
    }

    cursor
        .parens()?
        .items()?
        .into_iter()
        .map(|mut item| number(&mut item))
        .collect()
}

/// The plain number that `cursor` is all of.
pub(super) fn number(cursor: &mut Cursor<'_>) -> Read<u64> {
    let Token::Number(digits, _) = cursor.next()? else {
        return Err(Unread);
    };

    cursor.finish()?;

    digits.parse().map_err(|_| Unread)
}
