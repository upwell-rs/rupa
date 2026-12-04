use rupa::prelude::*;

#[derive(Entity)]
#[entity(table = "authors")]
pub struct Author { #[id] id: i64, name: String }

#[derive(Entity)]
#[entity(table = "books", unique_keys((author_id, seq)))]
pub struct Book { #[id] id: i64, #[column(references = Author)] author_id: i64, seq: i32 }

#[derive(Aggregate)]
pub struct BooksPerAuthor {
    #[group_by(Book::AUTHOR_ID)]
    author: i64,
    #[group_by(Author::NAME)]
    name: String,
    #[count]
    books: i64,
}

#[derive(Aggregate)]
pub struct BooksPerSeq {
    #[group_by(Book::AUTHOR_ID)]
    author: i64,
    #[group_by(Book::SEQ)]
    seq: i32,
    #[count]
    books: i64,
}

#[query(entity = Book, inner_join = Author, order_by = Book::id, after = $after, limit = 2)]
fn books_with_author(after: Option<&Cursor>) -> CursorPage<(Book, Author)>;

#[query(entity = Book, left_join = Author on Author::id == Book::author_id, order_by = Book::author_id, order_by = Book::seq, after = $after, limit = 2)]
fn books_by_number(after: Option<&Cursor>) -> CursorPage<(Book, Option<Author>)>;

#[query(entity = Author, inner_join = Book, order_by = Author::id, after = $after, limit = 2)]
fn authors_with_books(after: Option<&Cursor>) -> CursorPage<(Author, Book)>;

#[query(entity = Author, left_join = Book via Book::author, order_by = Author::id, after = $after, limit = 2)]
fn authors_via(after: Option<&Cursor>) -> CursorPage<(Author, Option<Book>)>;

#[query(entity = Author, inner_join = Book on Book::author_id == Author::id, order_by = Author::id, order_by = Book::seq, after = $after, limit = 2)]
fn authors_by_number(after: Option<&Cursor>) -> CursorPage<(Author, Book)>;

#[query(entity = Book, inner_join = Author, order_by = author, after = $after, limit = 2)]
fn per_author(after: Option<&Cursor>) -> CursorPage<BooksPerAuthor>;

#[query(entity = Book, inner_join = Author, order_by = name, after = $after, limit = 2)]
fn per_name(after: Option<&Cursor>) -> CursorPage<BooksPerAuthor>;

#[query(entity = Book, order_by = seq, after = $after, limit = 2)]
fn per_seq(after: Option<&Cursor>) -> CursorPage<BooksPerSeq>;

#[query(entity = Book, order_by = author, order_by = seq, after = $after, limit = 2)]
fn per_book_number(after: Option<&Cursor>) -> CursorPage<BooksPerSeq>;

fn main() {}
