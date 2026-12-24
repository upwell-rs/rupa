//! Types as a statement writes them, spelled as `format_type` spells them.

use sqlparser::tokenizer::Token;

use crate::fold::keywords::INTERVAL_FIELDS;
use crate::fold::sql::change::{BaseType, DataType};
use crate::fold::sql::cursor::{Cursor, Read, Unread};

/// The most digits of a second PostgreSQL keeps.
const MOST_PRECISION: u32 = 6;

/// The types of `pg_catalog` a column can have that are written as they are
/// spelled. An unqualified name means one of these before any other.
const PLAIN: [&str; 63] = [
    "aclitem",
    "box",
    "bytea",
    "cid",
    "cidr",
    "circle",
    "cstring",
    "date",
    "datemultirange",
    "daterange",
    "gtsvector",
    "inet",
    "int2vector",
    "int4multirange",
    "int4range",
    "int8multirange",
    "int8range",
    "json",
    "jsonb",
    "jsonpath",
    "line",
    "lseg",
    "macaddr",
    "macaddr8",
    "money",
    "name",
    "nummultirange",
    "numrange",
    "oid",
    "oidvector",
    "path",
    "pg_brin_bloom_summary",
    "pg_dependencies",
    "pg_lsn",
    "pg_mcv_list",
    "pg_ndistinct",
    "pg_node_tree",
    "pg_snapshot",
    "point",
    "polygon",
    "refcursor",
    "regclass",
    "regcollation",
    "regconfig",
    "regdictionary",
    "regnamespace",
    "regoper",
    "regoperator",
    "regproc",
    "regprocedure",
    "regrole",
    "regtype",
    "text",
    "tid",
    "tsmultirange",
    "tsquery",
    "tsrange",
    "tstzmultirange",
    "tstzrange",
    "tsvector",
    "txid_snapshot",
    "uuid",
    "xid",
];

/// The words before and after the arguments of a type.
struct Spelled(&'static str, &'static str);

impl DataType {
    /// What `pg_catalog` calls the type, or the one it is an array of.
    pub(super) fn catalog_name(&self) -> &str {
        let spelled = match &self.base {
            BaseType::BuiltIn(spelled) => spelled.as_str(),
            BaseType::Named { name, .. } => return &name.name,
        };
        let zoned = spelled.ends_with(" with time zone");
        let word = spelled.split(['(', ' ']).next().unwrap_or(spelled);

        match word {
            "integer" => "int4",
            "bigint" => "int8",
            "smallint" => "int2",
            "boolean" => "bool",
            "real" => "float4",
            "double" => "float8",
            "character" if spelled.starts_with("character varying") => "varchar",
            "character" => "bpchar",
            "bit" if spelled.starts_with("bit varying") => "varbit",
            "time" if zoned => "timetz",
            "timestamp" if zoned => "timestamptz",
            _ => word.trim_matches('"'),
        }
    }
}

impl Cursor<'_> {
    pub(super) fn data_type(&mut self) -> Read<DataType> {
        let mut array = false;
        let base = match self.built_in()? {
            Some(spelled) => BaseType::BuiltIn(spelled),
            None => {
                let name = self.name()?;
                let arguments = self.arguments()?;
                let own = matches!(name.schema.as_deref(), None | Some("pg_catalog"));
                let element = name.name.strip_prefix('_');
                let elements = element.and_then(|element| internal(element, &arguments));

                array = own && elements.is_some();

                match internal(&name.name, &arguments)
                    .or(elements)
                    .filter(|_| own)
                {
                    Some(spelled) => BaseType::BuiltIn(spelled),
                    None => BaseType::Named { name, arguments },
                }
            }
        };

        array |= self.array()?;

        Ok(DataType { base, array })
    }

    /// The type of the column a `serial` makes, if one comes next.
    pub(super) fn serial(&mut self) -> Option<DataType> {
        let spelled = match self.word_ahead(0)?.to_ascii_lowercase().as_str() {
            "serial" | "serial4" => "integer",
            "bigserial" | "serial8" => "bigint",
            "smallserial" | "serial2" => "smallint",
            _ => return None,
        };

        self.at += 1;

        Some(DataType {
            base: BaseType::BuiltIn(spelled.to_owned()),
            array: false,
        })
    }

    /// The bounds that make the type before them an array of it.
    fn array(&mut self) -> Read<bool> {
        let mut array = self.eat(&["ARRAY"]);

        while self.eat_token(&Token::LBracket) {
            array = true;

            if matches!(self.peek(), Some(Token::Number(..))) {
                self.at += 1;
            }

            if !self.eat_token(&Token::RBracket) {
                return Err(Unread);
            }
        }

        Ok(array)
    }

    /// One of the types the grammar has words for; `None` for a name.
    fn built_in(&mut self) -> Read<Option<String>> {
        let Some(word) = self.word_ahead(0) else {
            return Ok(None);
        };

        if self.ahead(1) == Some(&Token::Period) {
            return Ok(None);
        }

        let word = word.to_ascii_lowercase();
        let start = self.at;

        self.at += 1;

        let spelled = match word.as_str() {
            "int" | "integer" => "integer".to_owned(),
            "smallint" => "smallint".to_owned(),
            "bigint" => "bigint".to_owned(),
            "real" => "real".to_owned(),
            "boolean" => "boolean".to_owned(),
            "double" => {
                self.expect(&["PRECISION"])?;

                "double precision".to_owned()
            }
            "float" => match self.number()? {
                Some(25..) | None => "double precision".to_owned(),
                Some(_) => "real".to_owned(),
            },
            "dec" | "decimal" => spell("numeric", &self.arguments()?),
            "national" => {
                if !self.eat_any(&["CHARACTER", "CHAR"]) {
                    return Err(Unread);
                }

                self.character()?
            }
            "character" | "char" | "nchar" => self.character()?,
            "bit" => {
                let varying = self.eat(&["VARYING"]);
                let arguments = self.arguments()?;

                match (varying, arguments.is_empty()) {
                    (true, _) => format!("bit varying{arguments}"),
                    (false, true) => "bit(1)".to_owned(),
                    (false, false) => format!("bit{arguments}"),
                }
            }
            "time" | "timestamp" => {
                let arguments = self.arguments()?;
                let zone = if self.eat(&["WITH", "TIME", "ZONE"]) {
                    " with time zone"
                } else {
                    self.eat(&["WITHOUT", "TIME", "ZONE"]);

                    " without time zone"
                };

                format!("{word}{}{zone}", precision(&arguments))
            }
            "interval" => {
                let mut spelled = word;

                while self.is_any(&INTERVAL_FIELDS) || self.is(&["TO"]) {
                    spelled.push(' ');
                    spelled.push_str(&self.ident()?);
                }

                spelled.push_str(&precision(&self.arguments()?));

                spelled
            }
            _ => {
                self.at = start;

                return Ok(None);
            }
        };

        Ok(Some(spelled))
    }

    /// The rest of `character`: `[VARYING] [(n)]`.
    fn character(&mut self) -> Read<String> {
        let varying = self.eat(&["VARYING"]);
        let arguments = self.arguments()?;

        Ok(match (varying, arguments.is_empty()) {
            (true, _) => format!("character varying{arguments}"),
            (false, true) => "character(1)".to_owned(),
            (false, false) => format!("character{arguments}"),
        })
    }

    /// The arguments of a type in parentheses, without spaces; empty if it
    /// has none.
    fn arguments(&mut self) -> Read<String> {
        let start = self.at;

        self.skip_parens()?;

        Ok(self.statement.tokens[start..self.at]
            .iter()
            .map(|own| own.token.to_string())
            .collect())
    }

    /// A number in parentheses.
    fn number(&mut self) -> Read<Option<u32>> {
        let arguments = self.arguments()?;

        if arguments.is_empty() {
            return Ok(None);
        }

        inner(&arguments).parse().map(Some).map_err(|_| Unread)
    }
}

/// The type of `pg_catalog` named `name`, if it is one a column can have.
fn internal(name: &str, arguments: &str) -> Option<String> {
    if PLAIN.contains(&name) {
        return Some(name.to_owned() + arguments);
    }

    let Spelled(before, after) = match name {
        "int2" => Spelled("smallint", ""),
        "int4" => Spelled("integer", ""),
        "int8" => Spelled("bigint", ""),
        "float4" => Spelled("real", ""),
        "float8" => Spelled("double precision", ""),
        "bool" => Spelled("boolean", ""),
        "numeric" => return Some(spell("numeric", arguments)),
        "varchar" => Spelled("character varying", ""),
        "bpchar" if arguments.is_empty() => Spelled("bpchar", ""),
        "bpchar" => Spelled("character", ""),
        "char" => Spelled("\"char\"", ""),
        "varbit" => Spelled("bit varying", ""),
        "bit" if arguments.is_empty() => Spelled("\"bit\"", ""),
        "bit" => Spelled("bit", ""),
        "time" => Spelled("time", " without time zone"),
        "timetz" => Spelled("time", " with time zone"),
        "timestamp" => Spelled("timestamp", " without time zone"),
        "timestamptz" => Spelled("timestamp", " with time zone"),
        "interval" => Spelled("interval", ""),
        _ => return None,
    };
    let arguments = if name.starts_with("time") || name == "interval" {
        precision(arguments)
    } else {
        arguments.to_owned()
    };

    Some(format!("{before}{arguments}{after}"))
}

/// `name` with `arguments`, of which PostgreSQL adds a scale left out.
fn spell(name: &str, arguments: &str) -> String {
    if arguments.is_empty() || arguments.contains(',') {
        format!("{name}{arguments}")
    } else {
        format!("{name}({},0)", inner(arguments))
    }
}

/// `arguments` with no more digits of a second than PostgreSQL keeps.
fn precision(arguments: &str) -> String {
    match inner(arguments).parse::<u32>() {
        Ok(digits) => format!("({})", digits.min(MOST_PRECISION)),
        Err(_) => arguments.to_owned(),
    }
}

fn inner(arguments: &str) -> &str {
    arguments.trim_start_matches('(').trim_end_matches(')')
}
