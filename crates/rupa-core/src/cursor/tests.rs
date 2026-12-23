use super::codec;
use super::key::{and, or};
use super::rows::page;
use super::*;
use crate::column::{ColumnMeta, ScalarCodec, column_meta};
use crate::entity::{FromRow, Relation, UniqueKey};
use crate::error::ResultError;
use crate::ir::{
    BinOp, ColumnRef, Direction, ExprNode, FromClause, OrderBy, Select, TableRef, UnOp,
};
use crate::row::{Row, ValueRows};
use crate::value::{SqlType, Value};

/// Books keyed by `id`, with a unique `isbn` and a nullable unique `slug`.
struct Book;

impl Relation for Book {
    const TABLE: TableRef = TableRef::new("books");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key(),
        column_meta::<i32, ScalarCodec<i32>>("year", "published"),
        column_meta::<String, ScalarCodec<String>>("isbn", "isbn"),
        column_meta::<Option<String>, ScalarCodec<Option<String>>>("slug", "slug"),
    ];
    const UNIQUE_KEYS: Option<&'static [UniqueKey]> =
        Some(&[UniqueKey::new(&["isbn"]), UniqueKey::new(&["slug"])]);
}

/// A row's first column, its id.
#[derive(Debug, PartialEq)]
struct Id(i64);

impl FromRow for Id {
    fn from_row(row: &dyn Row) -> Result<Self, ResultError> {
        match row.get(0, SqlType::I64)? {
            Value::I64(id) => Ok(Self(id)),
            _ => Err(ResultError::ShapeMismatch),
        }
    }
}

/// Sort keys: a column name and its direction.
type Keys<'keys> = &'keys [(&'static str, Direction)];

fn select(keys: &[(&'static str, Direction)]) -> Select {
    Select {
        from: FromClause::Table(Book::TABLE),
        projection: Book::COLUMNS
            .iter()
            .map(|c| ExprNode::Column(ColumnRef::new(c.name)))
            .collect(),
        filter: None,
        group_by: Vec::new(),
        having: None,
        order_by: keys
            .iter()
            .map(|(name, direction)| OrderBy {
                expr: ExprNode::Column(ColumnRef::new(name)),
                direction: *direction,
            })
            .collect(),
        limit: None,
        offset: None,
    }
}

fn keyset(keys: &[(&'static str, Direction)]) -> Keyset {
    match Keyset::of::<Book>(&mut select(keys)) {
        Ok(keyset) => keyset,
        Err(e) => panic!("{keys:?} should be a keyset: {e}"),
    }
}

fn position(keyset: &Keyset, values: &[Value]) -> Position {
    let cursor = Cursor(codec::encode(keyset.fingerprint, values).expect("encodable"));

    cursor.position().expect("well formed")
}

fn column(name: &'static str) -> Box<ExprNode> {
    Box::new(ExprNode::Column(ColumnRef::new(name)))
}

fn param(value: Value) -> Box<ExprNode> {
    Box::new(ExprNode::Value(value))
}

#[test]
fn values_round_trip() {
    let values = vec![
        Value::Null(SqlType::Bool),
        Value::Bool(true),
        Value::I16(-2),
        Value::I32(i32::MIN),
        Value::I64(i64::MAX),
        Value::F32(1.5),
        Value::F64(-0.25),
        Value::Text("héllo, wörld".into()),
        Value::Text(String::new()),
        Value::Bytes(vec![0, 255, 7].into()),
        #[cfg(feature = "uuid")]
        Value::Uuid(uuid::Uuid::from_u128(0x0123_4567_89ab_cdef)),
        #[cfg(feature = "chrono")]
        Value::Date(chrono::NaiveDate::from_ymd_opt(1999, 12, 31).expect("a date")),
        #[cfg(feature = "chrono")]
        Value::TimestampTz(
            chrono::DateTime::from_timestamp(1_700_000_000, 123_456_789).expect("an instant"),
        ),
    ];

    for n in 0..=values.len() {
        let text = codec::encode(42, &values[..n]).expect("encodable");

        assert!(
            text.bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_'),
            "{text}"
        );
        assert_eq!(codec::decode(&text), Ok((42, values[..n].to_vec())));
    }
}

#[test]
fn altered_cursors_are_malformed() {
    let text = codec::encode(7, &[Value::I64(10), Value::Text("ten".into())]).expect("encodable");
    let mut altered = text.clone().into_bytes();

    altered[6] = if altered[6] == b'A' { b'B' } else { b'A' };

    let cases = [
        String::from_utf8(altered).expect("ascii"),
        text[..text.len() - 3].to_owned(),
        format!("{text}AAAA"),
        "not a cursor!".to_owned(),
        String::new(),
    ];

    for case in cases {
        assert_eq!(
            case.parse::<Cursor>(),
            Err(CursorError::Malformed),
            "{case}"
        );
    }

    assert_eq!(text.parse::<Cursor>().map(|c| c.0), Ok(text));
}

#[test]
fn sort_keys_must_hold_a_unique_key() {
    let cases: [(Keys<'_>, Result<(), CursorError>); 6] = [
        (
            &[("published", Direction::Desc), ("id", Direction::Asc)],
            Ok(()),
        ),
        (&[("isbn", Direction::Asc)], Ok(())),
        (
            &[("published", Direction::Asc)],
            Err(CursorError::NotUnique),
        ),
        (&[("slug", Direction::Asc)], Err(CursorError::NotUnique)),
        (&[], Err(CursorError::NotUnique)),
        (
            &[("nope", Direction::Asc), ("id", Direction::Asc)],
            Err(CursorError::NotAColumn { position: 0 }),
        ),
    ];

    for (keys, expected) in cases {
        assert_eq!(
            Keyset::of::<Book>(&mut select(keys)).map(|_| ()),
            expected,
            "{keys:?}"
        );
    }
}

#[test]
fn fields_name_sort_keys_at_compile_time() {
    const fn unique(fields: &[&str]) -> bool {
        unique_order(
            Book::COLUMNS,
            Book::ID_COLUMNS,
            Book::UNIQUE_KEYS,
            fields,
            true,
        )
    }

    const {
        assert!(unique(&["year", "id"]));
        assert!(unique(&["isbn"]));
        assert!(!unique(&["year"]));
        assert!(!unique(&["year", "slug"]));
    }
}

#[test]
fn a_cursor_of_another_order_is_refused() {
    let by_id = keyset(&[("id", Direction::Asc)]);
    let by_id_desc = keyset(&[("id", Direction::Desc)]);
    let by_isbn = keyset(&[("isbn", Direction::Asc)]);
    let cursor = position(&by_id, &[Value::I64(3)]);

    assert!(by_id.after(cursor.clone()).is_ok());
    assert_eq!(
        by_id_desc.after(cursor.clone()),
        Err(CursorError::OtherQuery)
    );
    assert_eq!(by_isbn.after(cursor), Err(CursorError::OtherQuery));
}

#[test]
fn a_cursor_of_the_wrong_shape_is_refused() {
    let keyset = keyset(&[("published", Direction::Asc), ("id", Direction::Asc)]);
    let cases = [
        (
            vec![Value::I32(1)],
            CursorError::KeyCount {
                expected: 2,
                found: 1,
            },
        ),
        (
            vec![Value::I64(1), Value::I64(2)],
            CursorError::KeyType {
                column: "published",
                expected: SqlType::I32,
                found: SqlType::I64,
            },
        ),
        (
            vec![Value::I32(1), Value::Null(SqlType::I64)],
            CursorError::UnexpectedNull { column: "id" },
        ),
    ];

    for (values, expected) in cases {
        assert_eq!(
            keyset.after(position(&keyset, &values)),
            Err(expected),
            "{values:?}"
        );
    }
}

#[test]
fn one_direction_over_not_null_keys_is_a_row_comparison() {
    let keyset = keyset(&[("published", Direction::Desc), ("id", Direction::Desc)]);
    let after = keyset.after(position(&keyset, &[Value::I32(2000), Value::I64(5)]));

    assert_eq!(
        after,
        Ok(ExprNode::RowCompare {
            op: BinOp::Lt,
            left: vec![*column("published"), *column("id")],
            right: vec![*param(Value::I32(2000)), *param(Value::I64(5))],
        })
    );
}

#[test]
fn mixed_directions_expand_to_ties() {
    let keyset = keyset(&[("published", Direction::Desc), ("id", Direction::Asc)]);
    let after = keyset.after(position(&keyset, &[Value::I32(2000), Value::I64(5)]));
    let year_before = ExprNode::Binary(BinOp::Lt, column("published"), param(Value::I32(2000)));
    let year_tie = ExprNode::Binary(BinOp::Eq, column("published"), param(Value::I32(2000)));
    let id_after = ExprNode::Binary(BinOp::Gt, column("id"), param(Value::I64(5)));

    assert_eq!(after, Ok(or(year_before, and(year_tie, id_after))));
}

#[test]
fn nulls_sort_last_ascending_and_first_descending() {
    let ascending = keyset(&[("slug", Direction::Asc), ("id", Direction::Asc)]);
    let descending = keyset(&[("slug", Direction::Desc), ("id", Direction::Asc)]);
    let text = || Value::Text("b".into());
    let null = || Value::Null(SqlType::Text);
    let id_after = || ExprNode::Binary(BinOp::Gt, column("id"), param(Value::I64(5)));
    let slug = |op| ExprNode::Unary(op, column("slug"));
    let slug_cmp = |op| ExprNode::Binary(op, column("slug"), param(text()));
    let cases = [
        (
            &ascending,
            text(),
            or(
                or(slug_cmp(BinOp::Gt), slug(UnOp::IsNull)),
                and(slug_cmp(BinOp::Eq), id_after()),
            ),
        ),
        (&ascending, null(), and(slug(UnOp::IsNull), id_after())),
        (
            &descending,
            text(),
            or(slug_cmp(BinOp::Lt), and(slug_cmp(BinOp::Eq), id_after())),
        ),
        (
            &descending,
            null(),
            or(slug(UnOp::IsNotNull), and(slug(UnOp::IsNull), id_after())),
        ),
    ];

    for (keyset, value, expected) in cases {
        let description = format!("{value:?}");
        let after = keyset.after(position(keyset, &[value, Value::I64(5)]));

        assert_eq!(after, Ok(expected), "{description}");
    }
}

#[test]
fn a_full_page_carries_the_cursor_of_its_last_row() {
    let keyset = keyset(&[("id", Direction::Asc)]).limited(Some(2));
    let row = |id: i64| {
        vec![
            Value::I64(id),
            Value::I32(2000),
            Value::Text(format!("isbn-{id}")),
            Value::Null(SqlType::Text),
        ]
    };
    let full: CursorPage<Id> =
        page(&mut ValueRows::new(vec![row(1), row(2), row(3)]), &keyset).expect("a page");
    let last: CursorPage<Id> =
        page(&mut ValueRows::new(vec![row(4), row(5)]), &keyset).expect("a page");
    let next = full.next.expect("a next page");

    assert_eq!(full.items, [Id(1), Id(2)]);
    assert_eq!(next.position().map(|p| p.values), Ok(vec![Value::I64(2)]));
    assert_eq!(last.items, [Id(4), Id(5)]);
    assert_eq!(last.next, None);
}

/// A composite sorts only on PostgreSQL, so it is no cursor key: neither
/// its type nor a value of it.
#[test]
fn a_composite_is_no_cursor_key() {
    use crate::custom::{CompositeField, CompositeValue, CustomType, TypeName};
    use crate::schema::ColumnType;

    static POINT: CustomType = CustomType::composite(
        TypeName::new(None, "point", r#""point""#),
        &[CompositeField::new(
            "x",
            SqlType::I32,
            ColumnType::from_sql(SqlType::I32),
        )],
    );
    let value = Value::Composite(CompositeValue::new(&POINT, vec![Value::I32(1)]));

    assert!(matches!(
        codec::type_code(SqlType::Custom(&POINT)),
        Err(CursorError::CompositeKey)
    ));
    assert!(matches!(
        codec::encode(0, &[value]),
        Err(CursorError::CompositeKey)
    ));
}
