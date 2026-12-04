mod build;
mod compile;

use super::*;
use crate::column::{ColumnMeta, Reference, ScalarCodec, column_meta};
use crate::cursor::SourceKeys;
use crate::entity::{Relation, UniqueKey};
use crate::ir::{BinOp, ColumnRef, ExprNode, FromClause, Join, JoinKind, SourceId, TableRef};

/// Authors: the parents.
struct Author;

impl Relation for Author {
    const TABLE: TableRef = TableRef::new("authors");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key(),
        column_meta::<String, ScalarCodec<String>>("name", "name"),
        column_meta::<Option<String>, ScalarCodec<Option<String>>>("code", "code"),
    ];
}

/// Books: children of an author, numbered within it (unique
/// `(author_id, seq)`), with a nullable unique `slug`.
struct Book;

impl Relation for Book {
    const TABLE: TableRef = TableRef::new("books");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key(),
        column_meta::<i64, ScalarCodec<i64>>("author_id", "author_id").references(Reference {
            table: TableRef::new("authors"),
            columns: &["id"],
        }),
        column_meta::<i32, ScalarCodec<i32>>("seq", "seq"),
        column_meta::<Option<String>, ScalarCodec<Option<String>>>("slug", "slug"),
    ];
    const UNIQUE_KEYS: Option<&'static [UniqueKey]> = Some(&[
        UniqueKey::new(&["author_id", "seq"]),
        UniqueKey::new(&["slug"]),
    ]);
}

/// Chapters: children of a book.
struct Chapter;

impl Relation for Chapter {
    const TABLE: TableRef = TableRef::new("chapters");
    const ID_COLUMNS: &'static [&'static str] = &["id"];
    const COLUMNS: &'static [ColumnMeta] = &[
        column_meta::<i64, ScalarCodec<i64>>("id", "id").primary_key(),
        column_meta::<i64, ScalarCodec<i64>>("book_id", "book_id"),
        column_meta::<Option<String>, ScalarCodec<Option<String>>>("code", "code"),
    ];
}

fn col(source: u16, name: &'static str) -> ExprNode {
    ExprNode::Column(ColumnRef::of(SourceId(source), name))
}

fn eq(l: ExprNode, r: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::Eq, Box::new(l), Box::new(r))
}

fn and(l: ExprNode, r: ExprNode) -> ExprNode {
    ExprNode::Binary(BinOp::And, Box::new(l), Box::new(r))
}

/// `base` joined with `joins`: (kind, table, condition).
fn from(base: TableRef, joins: Vec<(JoinKind, TableRef, ExprNode)>) -> FromClause {
    FromClause::Join {
        base,
        joins: joins
            .into_iter()
            .map(|(kind, table, on)| Join { kind, table, on })
            .collect(),
    }
}

/// Whether sort keys `keys` fix every source of `from`.
fn unique(from: &FromClause, sources: &[SourceKeys], keys: &[(u16, &'static str)]) -> bool {
    let keys: Vec<_> = keys
        .iter()
        .map(|(source, name)| ColumnRef::of(SourceId(*source), name))
        .collect();

    fixed_by(from, sources, keys.iter(), |fixed| fixed.every_source())
}

/// Books joined to their author, `kind`.
fn books_to_authors(kind: JoinKind) -> FromClause {
    from(
        Book::TABLE,
        vec![(kind, Author::TABLE, eq(col(0, "author_id"), col(1, "id")))],
    )
}

/// Authors joined to their books, `kind`.
fn authors_to_books(kind: JoinKind) -> FromClause {
    from(
        Author::TABLE,
        vec![(kind, Book::TABLE, eq(col(1, "author_id"), col(0, "id")))],
    )
}

const BOOK_AUTHOR: &[SourceKeys] = &[SourceKeys::of::<Book>(), SourceKeys::of::<Author>()];
const AUTHOR_BOOK: &[SourceKeys] = &[SourceKeys::of::<Author>(), SourceKeys::of::<Book>()];
