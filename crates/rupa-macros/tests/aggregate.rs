//! Models with aggregate fields and grouped `#[query]`s: the SQL they render
//! and their results on the memory backend.

use std::fmt::Write as _;

use rupa::Postgres;
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "authors", insert)]
pub struct Author {
    #[id]
    id: i64,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "books", insert)]
pub struct Book {
    #[id]
    id: i64,
    #[column(references = Author, relation = author)]
    author_id: i64,
    pages: Option<i32>,
    title: String,
}

/// Books per author name, over the books joined to their authors.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Book, inner_join = Author)]
struct BooksPerAuthor {
    #[group_by(Author::name)]
    author: String,
    #[count(id)]
    books: i64,
    #[sum(pages)]
    pages: Option<i64>,
    #[avg(pages)]
    avg_pages: Option<f64>,
    #[max(title)]
    last_title: Option<String>,
}

/// Books per author id, without the authors.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Book)]
struct PerAuthorId {
    #[group_by(author_id)]
    author_id: i64,
    #[count]
    rows: i64,
    #[count_distinct(pages)]
    lengths: i64,
    #[min(pages)]
    shortest: Option<i32>,
}

/// Every book in one row.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Book)]
struct Totals {
    #[count]
    books: i64,
    #[sum(pages)]
    pages: Option<i64>,
}

/// Grouped by the author's primary key, so its name reads as is.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Book, inner_join = Author)]
struct NamedAuthor {
    #[group_by(Author::id)]
    id: i64,
    #[from(Author::name)]
    name: String,
    #[count(id)]
    books: i64,
}

/// Grouped by a name, which determines no id.
#[derive(Debug, PartialEq, Model)]
#[model(entity = Author)]
struct IdPerName {
    #[group_by(name)]
    name: String,
    #[from(id)]
    id: i64,
}

#[query(order_by = name desc)]
fn named_authors() -> Vec<NamedAuthor>;

#[query(having = books > $min, order_by = books desc)]
fn prolific(min: i64) -> Vec<BooksPerAuthor>;

#[query(having = count(Book::id) > $min && sum(Book::pages) >= $pages)]
fn prolific_by_expression(min: i64, pages: i64) -> Vec<BooksPerAuthor>;

#[query(having = books > $min && sum(Book::pages) >= $pages, order_by = books desc)]
fn prolific_and_long(min: i64, pages: i64) -> Vec<BooksPerAuthor>;

#[query(filter = Book::id > $after, order_by = count() desc, order_by = author_id)]
fn per_author_id_after(after: i64) -> Vec<PerAuthorId>;

#[query(having = min(Book::pages) < 200, order_by = shortest asc)]
fn short_shelves() -> Vec<PerAuthorId>;

/// A field and an aggregate of the base in one `having` condition.
#[query(having = rows > 1 && max(Book::pages) < 400, order_by = rows desc)]
fn mixed() -> Vec<PerAuthorId>;

/// A field and an aggregate of the joined table in one `having` condition.
#[query(having = books > 1 && count_distinct(Author::id) == 1)]
fn mixed_over_a_join() -> Vec<BooksPerAuthor>;

#[query]
fn book_totals() -> Totals;

#[query(order_by = author_id, page = $page)]
fn per_author_page(page: Page) -> Vec<PerAuthorId>;

#[query(entity = Book, count, filter = pages is_null)]
fn without_pages() -> i64;

#[query(entity = Book, inner_join = Author, count, filter = Author::name == $name)]
fn books_by(name: &str) -> i64;

#[query(entity = Book, count, having = count() > $min)]
fn groups_over(min: i64) -> i64;

#[query(entity = Book, having = count() > $min)]
fn any_group_over(min: i64) -> bool;

#[query(entity = Book, inner_join = Author, count, having = count_distinct(Author::id) > $min)]
fn joined_groups_over(min: i64) -> i64;

/// A model named as the entity: its groups counted, over a filter and a
/// `having` on its fields.
#[query(entity = PerAuthorId, count, filter = Book::pages > 100, having = rows > 1)]
fn per_author_ids_counted() -> i64;

/// A model named as the entity: whether it has a row.
#[query(entity = PerAuthorId, filter = Book::pages > 100)]
fn any_per_author_id() -> bool;

fn pg<R>(q: &Query<R>) -> String {
    let r = rupa::sql::render_query(q, &Postgres).expect("render");
    let mut out = r.sql;

    for (i, p) in r.params.iter().enumerate() {
        let _ = write!(out, "\n${} = {p:?}", i + 1);
    }

    out
}

fn per_author() -> Query<Vec<BooksPerAuthor>> {
    select::<BooksPerAuthor>()
        .having(|r| r.books.gt(1))
        .order_by(|r| r.books.desc())
        .all()
}

fn per_author_id() -> Query<Vec<PerAuthorId>> {
    select::<PerAuthorId>()
        .filter(|_| Book::ID.gt(0))
        .having(|_| count(Book::ID).ge(1))
        .having(|r| r.shortest.lt(500))
        .order_by(|r| r.author_id.asc())
        .all()
}

/// A field and an aggregate in one sort key.
fn sorted_by_an_expression() -> Query<Vec<PerAuthorId>> {
    select::<PerAuthorId>()
        .order_by(|r| r.rows.gt(r.lengths).desc())
        .all()
}

fn totals() -> Query<Totals> {
    select::<Totals>().one()
}

#[test]
fn rendered_sql() {
    let all = [
        pg(&per_author()),
        pg(&per_author_id()),
        pg(&totals()),
        pg(&prolific(1)),
        pg(&prolific_by_expression(1, 10)),
        pg(&prolific_and_long(1, 400)),
        pg(&mixed()),
        pg(&mixed_over_a_join()),
        pg(&sorted_by_an_expression()),
        pg(&per_author_id_after(0)),
        pg(&short_shelves()),
        pg(&book_totals()),
        pg(&per_author_page(Page::new(1, 1))),
        pg(&without_pages()),
        pg(&books_by("ann")),
        pg(&groups_over(3)),
        pg(&any_group_over(3)),
        pg(&joined_groups_over(1)),
        pg(&named_authors()),
    ];

    insta::assert_snapshot!(all.join("\n---\n"));
}

fn db() -> MemoryDb {
    let mut db = MemoryDb::new();
    let author = |id, name: &str| Author {
        id,
        name: name.into(),
    };
    let book = |id, author_id, pages, title: &str| Book {
        id,
        author_id,
        pages,
        title: title.into(),
    };

    db.register::<Author>().register::<Book>();
    insert::<Author>()
        .values(&[author(1, "ann"), author(2, "bo"), author(3, "cy")])
        .affected()
        .execute(&db)
        .expect("authors");
    insert::<Book>()
        .values(&[
            book(10, 1, Some(100), "a"),
            book(11, 1, Some(300), "c"),
            book(12, 1, None, "b"),
            book(13, 2, Some(50), "z"),
        ])
        .affected()
        .execute(&db)
        .expect("books");

    db
}

#[test]
fn aggregates_decode_into_their_structs() {
    let db = db();

    let per_author = per_author().execute(&db).expect("per author");
    let per_id = per_author_id().execute(&db).expect("per author id");
    let totals = totals().execute(&db).expect("totals");

    assert_eq!(
        per_author,
        [BooksPerAuthor {
            author: "ann".into(),
            books: 3,
            pages: Some(400),
            avg_pages: Some(200.0),
            last_title: Some("c".into()),
        }]
    );
    assert_eq!(
        per_id,
        [
            PerAuthorId {
                author_id: 1,
                rows: 3,
                lengths: 2,
                shortest: Some(100),
            },
            PerAuthorId {
                author_id: 2,
                rows: 1,
                lengths: 1,
                shortest: Some(50),
            },
        ]
    );
    assert_eq!(
        totals,
        Totals {
            books: 4,
            pages: Some(450),
        }
    );
}

#[test]
fn aggregate_queries_run() {
    let db = db();

    let prolific = prolific(1).execute(&db).expect("prolific");
    let by_expression = prolific_by_expression(2, 500)
        .execute(&db)
        .expect("by expression");
    let long = prolific_and_long(1, 400).execute(&db).expect("long");
    let too_long = prolific_and_long(1, 500).execute(&db).expect("too long");
    let mixed = mixed().execute(&db).expect("mixed");
    let joined = mixed_over_a_join().execute(&db).expect("mixed over a join");
    let after = per_author_id_after(10).execute(&db).expect("after");
    let short = short_shelves().execute(&db).expect("short");
    let totals = book_totals().execute(&db).expect("totals");
    let without = without_pages().execute(&db).expect("without pages");
    let by_ann = books_by("ann").execute(&db).expect("by ann");
    let second = per_author_page(Page::new(1, 1))
        .execute(&db)
        .expect("second page");

    assert_eq!(
        prolific
            .iter()
            .map(|r| (&*r.author, r.books))
            .collect::<Vec<_>>(),
        [("ann", 3)]
    );
    assert!(by_expression.is_empty(), "{by_expression:?}");
    assert_eq!(long.iter().map(|r| &*r.author).collect::<Vec<_>>(), ["ann"]);
    assert!(too_long.is_empty(), "{too_long:?}");
    assert_eq!(
        mixed
            .iter()
            .map(|r| (r.author_id, r.rows))
            .collect::<Vec<_>>(),
        [(1, 3)]
    );
    assert_eq!(
        joined.iter().map(|r| &*r.author).collect::<Vec<_>>(),
        ["ann"]
    );
    assert_eq!(
        after
            .iter()
            .map(|r| (r.author_id, r.rows))
            .collect::<Vec<_>>(),
        [(1, 2), (2, 1)]
    );
    assert_eq!(
        short.iter().map(|r| r.author_id).collect::<Vec<_>>(),
        [2, 1]
    );
    assert_eq!(totals.books, 4);
    assert_eq!((without, by_ann), (1, 3));
    assert_eq!(second.iter().map(|r| r.author_id).collect::<Vec<_>>(), [2]);
}

#[test]
fn mysql_reads_a_determined_column_in_having_as_its_minimum() {
    let query = select::<NamedAuthor>().having(|r| r.name.ne("x")).all();
    let sql = rupa::sql::render_query(&query, &rupa::MySql)
        .expect("render")
        .sql;

    assert!(sql.contains("HAVING MIN(`t1`.`name`) <> ?"), "{sql}");
}

#[test]
fn a_grouped_primary_key_determines_its_columns() {
    let db = db();

    let named = named_authors().execute(&db).expect("named");
    let undetermined = select::<IdPerName>().all();

    assert_eq!(
        named
            .iter()
            .map(|r| (r.id, &*r.name, r.books))
            .collect::<Vec<_>>(),
        [(2, "bo", 1), (1, "ann", 3)]
    );
    assert!(
        matches!(
            undetermined.statement().check_sources(),
            Err(rupa::SourceError::UngroupedColumn { column: "id", .. })
        ),
        "{undetermined:?}"
    );
}

#[test]
fn a_having_without_keys_makes_one_group_or_none() {
    let db = db();

    let counted = [3, 4].map(|min| groups_over(min).execute(&db).expect("count"));
    let exist = [3, 4].map(|min| any_group_over(min).execute(&db).expect("exists"));
    let joined = [1, 2].map(|min| joined_groups_over(min).execute(&db).expect("joined"));

    assert_eq!(counted, [1, 0]);
    assert_eq!(exist, [true, false]);
    assert_eq!(joined, [1, 0]);
}

#[test]
fn a_query_counts_and_checks_the_model_it_names() {
    let filtered = || select::<PerAuthorId>().filter(|_| Book::PAGES.gt(100));

    assert_eq!(
        pg(&per_author_ids_counted()),
        pg(&filtered().having(|r| r.rows.gt(1)).count())
    );
    assert_eq!(pg(&any_per_author_id()), pg(&filtered().exists()));
}
