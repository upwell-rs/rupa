//! `#[derive(Filter)]`: rendered SQL, and execution on the memory backend.

use std::fmt::Write as _;

use rupa::prelude::*;
use rupa::{JoinFilter, Postgres};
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
    author_id: i64,
    title: String,
    year: i32,
    status: String,
    tag: Option<String>,
    retired: Option<i64>,
}

#[derive(Debug, Default, Filter)]
#[filter(entity = Book)]
pub struct Years {
    #[filter(gte = year)]
    from: Option<i32>,
    #[filter(lt = Book::year)]
    to: Option<i32>,
}

#[derive(Debug, Default, Filter)]
#[filter(entity = Book)]
pub struct BookFilter {
    #[filter(eq = Book::author_id)]
    author: Option<i64>,
    #[filter(ilike = title)]
    title: Option<String>,
    #[filter(ne = status)]
    not_status: Option<String>,
    #[filter(is_in = status)]
    statuses: Option<Vec<String>>,
    #[filter(is_in = tag, empty = match_none)]
    tags: Option<Vec<String>>,
    #[filter(is_null = retired)]
    in_print: Option<bool>,
    #[filter(with = title_starts_with)]
    prefix: Option<String>,
    #[filter(flatten)]
    years: Years,
}

#[derive(Debug, Default, Filter)]
#[filter(entity = Book)]
pub struct ByAuthor {
    #[filter(eq = Author::name)]
    author_name: Option<String>,
    #[filter(flatten)]
    book: Option<BookFilter>,
}

/// One author's books: the author is required, the rest optional.
#[derive(Debug, Filter)]
#[filter(entity = Book)]
pub struct AuthorShelf {
    #[filter(eq = author_id)]
    author: i64,
    #[filter(is_in = status)]
    statuses: Vec<String>,
    #[filter(is_in = tag, empty = absent)]
    tags: Vec<String>,
    #[filter(is_null = retired)]
    in_print: bool,
    #[filter(gte = year)]
    from: Option<i32>,
}

fn title_starts_with(prefix: &String) -> Expr<bool, Book> {
    Book::TITLE.like(format!("{prefix}%"))
}

#[query(filter = $filter, order_by = id)]
fn search(filter: &BookFilter) -> Vec<Book>;

#[query(filter = $filter && status == "published", order_by = id)]
fn published(filter: &BookFilter) -> Vec<Book>;

#[query(
    inner_join = Author on Author::id == Book::author_id,
    filter = $filter && Author::name != $skip,
    order_by = Book::id
)]
fn by_author(filter: &ByAuthor, skip: &str) -> Vec<(Book, Author)>;

#[query(inner_join = Author on Author::id == Book::author_id, filter = $filter, order_by = Book::id)]
fn plain_in_join(filter: BookFilter) -> Vec<(Book, Author)>;

fn pg<R>(q: &Query<R>) -> String {
    let r = rupa::sql::render_query(q, &Postgres).expect("render");
    let mut out = r.sql;

    for (i, p) in r.params.iter().enumerate() {
        let _ = write!(out, "\n${} = {p:?}", i + 1);
    }

    out
}

fn full() -> BookFilter {
    BookFilter {
        author: Some(1),
        title: Some("%RUST%".into()),
        not_status: Some("draft".into()),
        statuses: Some(vec!["published".into(), "archived".into()]),
        tags: Some(vec!["db".into()]),
        in_print: Some(true),
        prefix: Some("The".into()),
        years: Years {
            from: Some(2000),
            to: Some(2030),
        },
    }
}

#[test]
fn rendered_sql() {
    let empty_lists = BookFilter {
        statuses: Some(Vec::new()),
        tags: Some(Vec::new()),
        ..BookFilter::default()
    };
    let joined = ByAuthor {
        author_name: Some("Ada".into()),
        book: Some(BookFilter {
            in_print: Some(true),
            ..BookFilter::default()
        }),
    };
    let all = [
        pg(&search(&BookFilter::default())),
        pg(&search(&full())),
        pg(&search(&empty_lists)),
        pg(&published(&BookFilter::default())),
        pg(&published(&BookFilter {
            author: Some(2),
            ..BookFilter::default()
        })),
        pg(&by_author(&ByAuthor::default(), "x")),
        pg(&by_author(&joined, "x")),
        pg(&plain_in_join(BookFilter {
            author: Some(1),
            ..BookFilter::default()
        })),
    ];

    insta::assert_snapshot!(all.join("\n---\n"));
}

#[test]
fn builders_take_filters() {
    let filter = BookFilter {
        author: Some(1),
        ..BookFilter::default()
    };
    let by_ref = select::<Book>().filter(&filter).all();
    let composed = select::<Book>()
        .filter(filter.condition().or(Book::YEAR.gt(2020)))
        .all();
    let empty = select::<Book>()
        .filter(BookFilter::default())
        .filter_opt(None::<Expr<bool, Book>>)
        .all();
    let optional = select::<Book>().filter_opt(Some(Book::YEAR.lt(2000))).all();
    let joined = select::<Book>()
        .inner_join_on::<Author>(|(b, a)| a.col(Author::ID).eq(b.col(Book::AUTHOR_ID)))
        .filter_by(&ByAuthor {
            author_name: Some("Ada".into()),
            book: None,
        })
        .all();

    insta::assert_snapshot!(
        [
            pg(&by_ref),
            pg(&composed),
            pg(&empty),
            pg(&optional),
            pg(&joined)
        ]
        .join("\n---\n")
    );
}

fn book(id: i64, author_id: i64, title: &str, year: i32, status: &str, tag: Option<&str>) -> Book {
    Book {
        id,
        author_id,
        title: title.into(),
        year,
        status: status.into(),
        tag: tag.map(Into::into),
        retired: (id == 4).then_some(2020),
    }
}

fn seeded() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Author>();
    db.register::<Book>();
    insert::<Author>()
        .values(&[
            Author {
                id: 1,
                name: "Ada".into(),
            },
            Author {
                id: 2,
                name: "Bob".into(),
            },
        ])
        .affected()
        .execute(&db)
        .expect("authors");
    insert::<Book>()
        .values(&[
            book(1, 1, "The Rust Book", 2018, "published", Some("db")),
            book(2, 1, "Trust Issues", 2005, "draft", None),
            book(3, 2, "The Art of SQL", 2010, "published", Some("sql")),
            book(4, 2, "Rusty Pipes", 1999, "archived", Some("db")),
        ])
        .affected()
        .execute(&db)
        .expect("books");

    db
}

fn ids(books: Vec<Book>) -> Vec<i64> {
    books.into_iter().map(|b| b.id).collect()
}

#[test]
fn filters_run_on_memory() {
    let db = seeded();
    let run = |filter: BookFilter| ids(search(&filter).execute(&db).expect("search"));

    assert_eq!(run(BookFilter::default()), [1, 2, 3, 4]);
    assert_eq!(run(full()), [1]);
    assert_eq!(
        run(BookFilter {
            title: Some("%rust%".into()),
            ..BookFilter::default()
        }),
        [1, 2, 4]
    );
    assert_eq!(
        run(BookFilter {
            statuses: Some(Vec::new()),
            ..BookFilter::default()
        }),
        [1, 2, 3, 4]
    );
    assert_eq!(
        run(BookFilter {
            tags: Some(Vec::new()),
            ..BookFilter::default()
        }),
        Vec::<i64>::new()
    );
    assert_eq!(
        run(BookFilter {
            in_print: Some(false),
            ..BookFilter::default()
        }),
        [4]
    );
    assert_eq!(
        run(BookFilter {
            years: Years {
                from: Some(2005),
                to: Some(2011),
            },
            ..BookFilter::default()
        }),
        [2, 3]
    );
    assert_eq!(
        ids(published(&BookFilter::default())
            .execute(&db)
            .expect("published")),
        [1, 3]
    );
}

#[test]
fn required_fields_always_add_their_condition() {
    let db = seeded();
    let statuses = || vec!["published".into(), "draft".into(), "archived".into()];
    let shelf = |author, from| AuthorShelf {
        author,
        statuses: statuses(),
        tags: Vec::new(),
        in_print: true,
        from,
    };
    let run = |filter: AuthorShelf| {
        ids(select::<Book>()
            .filter(&filter)
            .order_by(Book::ID.asc())
            .all()
            .execute(&db)
            .expect("shelf"))
    };
    let mut sql = String::new();

    write!(
        sql,
        "{}",
        pg(&select::<Book>().filter(shelf(2, None)).all())
    )
    .expect("sql");

    assert!(sql.contains(r#""author_id" = $1"#), "{sql}");
    assert!(sql.contains(r#""retired" IS NULL"#), "{sql}");
    assert!(sql.contains(r#""status" IN ("#), "{sql}");
    assert!(
        !sql.contains(r#""tag" IN"#),
        "an empty `absent` list adds nothing: {sql}"
    );

    assert_eq!(run(shelf(1, None)), [1, 2]);
    assert_eq!(run(shelf(2, None)), [3]);
    assert_eq!(run(shelf(1, Some(2010))), [1]);
    assert_eq!(
        run(AuthorShelf {
            statuses: Vec::new(),
            ..shelf(1, None)
        }),
        Vec::<i64>::new(),
        "an empty required list matches no row"
    );
    assert_eq!(
        run(AuthorShelf {
            tags: vec!["db".into()],
            ..shelf(1, None)
        }),
        [1]
    );
    assert_eq!(
        run(AuthorShelf {
            statuses: vec!["archived".into()],
            in_print: false,
            ..shelf(2, None)
        }),
        [4]
    );
}

#[test]
fn join_filters_run_on_memory() {
    let db = seeded();
    let joined = ByAuthor {
        author_name: Some("Bob".into()),
        book: Some(BookFilter {
            in_print: Some(true),
            ..BookFilter::default()
        }),
    };
    let rows = by_author(&joined, "nobody")
        .execute(&db)
        .expect("by author");
    let all = by_author(&ByAuthor::default(), "Ada")
        .execute(&db)
        .expect("all but Ada");

    assert_eq!(
        rows.iter().map(|(b, a)| (b.id, a.id)).collect::<Vec<_>>(),
        [(3, 2)]
    );
    assert_eq!(all.iter().map(|(b, _)| b.id).collect::<Vec<_>>(), [3, 4]);

    let sources =
        <(rupa::core::Src<Book, 0>, rupa::core::Src<Author, 1>) as rupa::core::Sources>::handles();
    let condition = JoinFilter::condition_over(&joined, &sources);

    assert!(format!("{condition:?}").contains("authors"));
}
