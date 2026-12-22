//! The keywords of PostgreSQL a name can't be written as without quotes.

/// Keywords that name nothing.
const RESERVED: &str = "all analyse analyze and any array as asc asymmetric both case cast check \
     collate column constraint create current_catalog current_date current_role current_time \
     current_timestamp current_user default deferrable desc distinct do else end except false \
     fetch for foreign from grant group having in initially intersect into lateral leading limit \
     localtime localtimestamp not null offset on only or order placing primary references \
     returning select session_user some symmetric system_user table then to trailing true union \
     unique user using variadic when where window with";

/// Keywords that only name a function or a type.
const OF_FUNCTIONS: &str = "authorization binary collation concurrently cross current_schema \
     freeze full ilike inner is isnull join left like natural notnull outer overlaps right \
     similar tablesample verbose";

/// Keywords that can name a column, but not a function or a type.
const OF_COLUMNS: &str = "between bigint bit boolean char character coalesce dec decimal exists \
     extract float greatest grouping inout int integer interval json json_array json_arrayagg \
     json_exists json_object json_objectagg json_query json_scalar json_serialize json_table \
     json_value least merge_action national nchar none normalize nullif numeric out overlay \
     position precision real row setof smallint substring time timestamp treat trim values \
     varchar xmlattributes xmlconcat xmlelement xmlexists xmlforest xmlnamespaces xmlparse xmlpi \
     xmlroot xmlserialize xmltable";

/// Whether the bare word `word` names nothing.
#[cfg(feature = "schema")]
pub(super) fn is_reserved(word: &str) -> bool {
    has(RESERVED, word)
}

/// Whether the bare word `word` can be a column.
pub(super) fn can_be_column(word: &str) -> bool {
    !has(RESERVED, word) && !has(OF_FUNCTIONS, word)
}

/// Whether PostgreSQL quotes `name` for being a keyword.
pub(super) fn is_quoted(name: &str) -> bool {
    !can_be_column(name) || has(OF_COLUMNS, name)
}

fn has(keywords: &str, word: &str) -> bool {
    keywords
        .split_ascii_whitespace()
        .any(|keyword| keyword.eq_ignore_ascii_case(word))
}
