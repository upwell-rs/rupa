//! `#[loaded]` fields: the statements that read them, and their rows on the
//! memory backend: nested, filtered, ordered, limited, paged, over a
//! composite key, and none at all.

use rupa::core::exec::{Outcome, Step};
use rupa::core::fetch::{Batch, Stream};
use rupa::core::ir::Statement;
use rupa::core::row::ValueRows;
use rupa::prelude::*;
use rupa::{LoadError, Postgres, ResultError, Sqlite, Value};
use rupa_driver_memory::MemoryDb;

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "users", insert)]
pub struct User {
    #[id]
    id: i64,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "posts", insert)]
pub struct Post {
    #[id]
    id: i64,
    #[column(references = User, relation = author)]
    author_id: i64,
    #[column(references = User, relation = editor)]
    editor_id: Option<i64>,
    title: String,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "comments", insert)]
pub struct Comment {
    #[id]
    id: i64,
    #[column(references = Post)]
    post_id: i64,
    body: String,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "profiles", insert)]
pub struct Profile {
    #[id]
    id: i64,
    #[column(references = User)]
    user_id: i64,
    bio: String,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(table = "items", insert)]
pub struct Item {
    #[id]
    stack: i64,
    #[id]
    key: i64,
}

#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[entity(
    table = "revisions",
    insert,
    foreign_key(fields = (item_stack, item_key), references = Item, relation = item)
)]
pub struct Revision {
    #[id]
    id: i64,
    item_stack: i64,
    item_key: i64,
}

/// A post with its comments, newest first.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Post)]
pub struct PostView {
    id: i64,
    title: String,
    #[loaded(order_by = id desc)]
    comments: Vec<Comment>,
}

/// An author with the two newest posts they wrote, the posts they edit
/// and their profile.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = User)]
pub struct Author {
    id: i64,
    name: String,
    #[loaded(via = Post::author, order_by = id desc, limit = 2)]
    latest: Vec<PostView>,
    #[loaded(via = Post::editor, filter = title != "draft")]
    edits: Vec<Post>,
    #[loaded]
    profile: Option<Profile>,
}

/// An item with its revisions, over the two-column key.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Item)]
pub struct History {
    stack: i64,
    key: i64,
    #[loaded]
    revisions: Vec<Revision>,
}

#[query(order_by = id)]
fn authors() -> Vec<Author>;

#[query(filter = id == $id)]
fn author(id: i64) -> Option<Author>;

#[query(entity = Author, count, filter = name != "cy")]
fn named_authors() -> i64;

#[query(entity = Author, filter = name == $name)]
fn author_named(name: &str) -> bool;

fn post(id: i64, author_id: i64, editor_id: Option<i64>, title: &str) -> Post {
    Post {
        id,
        author_id,
        editor_id,
        title: title.to_owned(),
    }
}

fn comment(id: i64, post_id: i64) -> Comment {
    Comment {
        id,
        post_id,
        body: format!("c{id}"),
    }
}

fn seeded() -> MemoryDb {
    let mut db = MemoryDb::new();
    let users = [(1, "ada"), (2, "bob"), (3, "cy")].map(|(id, name)| User {
        id,
        name: name.to_owned(),
    });
    let posts = [
        post(10, 1, Some(2), "one"),
        post(11, 1, None, "two"),
        post(12, 1, Some(2), "draft"),
        post(13, 2, Some(1), "four"),
    ];
    let comments = [
        comment(100, 10),
        comment(101, 10),
        comment(102, 12),
        comment(103, 13),
    ];
    let profiles = [Profile {
        id: 7,
        user_id: 2,
        bio: "hi".to_owned(),
    }];

    db.register::<User>();
    db.register::<Post>();
    db.register::<Comment>();
    db.register::<Profile>();
    db.register::<Item>();
    db.register::<Revision>();
    insert::<User>()
        .values(&users)
        .affected()
        .execute(&db)
        .expect("users");
    insert::<Post>()
        .values(&posts)
        .affected()
        .execute(&db)
        .expect("posts");
    insert::<Comment>()
        .values(&comments)
        .affected()
        .execute(&db)
        .expect("comments");
    insert::<Profile>()
        .values(&profiles)
        .affected()
        .execute(&db)
        .expect("profiles");

    db
}

fn view(post: &Post, comments: Vec<Comment>) -> PostView {
    PostView {
        id: post.id,
        title: post.title.clone(),
        comments,
    }
}

#[test]
fn every_level_loads_in_order() {
    let db = seeded();
    let posts = [
        post(10, 1, Some(2), "one"),
        post(11, 1, None, "two"),
        post(12, 1, Some(2), "draft"),
        post(13, 2, Some(1), "four"),
    ];
    let expected = vec![
        Author {
            id: 1,
            name: "ada".to_owned(),
            latest: vec![
                view(&posts[2], vec![comment(102, 12)]),
                view(&posts[1], vec![]),
            ],
            edits: vec![posts[3].clone()],
            profile: None,
        },
        Author {
            id: 2,
            name: "bob".to_owned(),
            latest: vec![view(&posts[3], vec![comment(103, 13)])],
            edits: vec![posts[0].clone()],
            profile: Some(Profile {
                id: 7,
                user_id: 2,
                bio: "hi".to_owned(),
            }),
        },
        Author {
            id: 3,
            name: "cy".to_owned(),
            latest: vec![],
            edits: vec![],
            profile: None,
        },
    ];

    let built = select::<Author>()
        .order_by(|a| a.id.asc())
        .all()
        .execute(&db);
    let queried = authors().execute(&db);

    assert_eq!(built.expect("authors"), expected);
    assert_eq!(queried.expect("authors"), expected);
}

#[test]
fn one_row_and_no_row_load_too() {
    let db = seeded();

    let bob = author(2).execute(&db).expect("bob");
    let nobody = author(9).execute(&db).expect("nobody");

    let bob = bob.expect("bob is there");

    assert_eq!(bob.latest.len(), 1);
    assert!(bob.profile.is_some());
    assert_eq!(nobody, None);
}

#[test]
fn a_model_counts_and_checks_existence_without_loading() {
    let db = seeded();

    let counted = named_authors().execute(&db).expect("a count");
    let found = author_named("bob").execute(&db).expect("bob");
    let missing = author_named("dee").execute(&db).expect("no dee");

    assert_eq!(counted, 2);
    assert!(found);
    assert!(!missing);
    assert!(matches!(
        named_authors().statement(),
        Statement::Select(select) if select.projection.len() == 1
    ));
}

#[test]
fn a_page_loads_its_rows_only() {
    let db = seeded();

    let page = select::<Author>()
        .order_by(|a| a.id.asc())
        .page(Page::first(1))
        .paged()
        .execute(&db)
        .expect("a page");
    let cursor = select::<Author>()
        .order_by(|a| a.id.asc())
        .limit(2)
        .cursor_page()
        .execute(&db)
        .expect("a cursor page");

    assert_eq!(page.total, 3);
    assert_eq!(page.items.len(), 1);
    assert_eq!(page.items[0].latest.len(), 2);
    assert_eq!(cursor.items.len(), 2);
    assert_eq!(cursor.items[1].edits.len(), 1);
    assert!(cursor.next.is_some());
}

#[test]
fn a_composite_key_loads_with_a_row_value_in() {
    let mut db = MemoryDb::new();
    let items = [(1, 1), (1, 2), (2, 1)].map(|(stack, key)| Item { stack, key });
    let revisions = [(1, 1, 2), (2, 1, 2), (3, 2, 1)].map(|(id, item_stack, item_key)| Revision {
        id,
        item_stack,
        item_key,
    });

    db.register::<Item>();
    db.register::<Revision>();
    insert::<Item>()
        .values(&items)
        .affected()
        .execute(&db)
        .expect("items");
    insert::<Revision>()
        .values(&revisions)
        .affected()
        .execute(&db)
        .expect("revisions");

    let rows = select::<History>()
        .order_by(|h| h.stack.asc())
        .order_by(|h| h.key.asc())
        .all()
        .execute(&db)
        .expect("histories");
    let counts: Vec<usize> = rows.iter().map(|h| h.revisions.len()).collect();

    assert_eq!(counts, [0, 2, 1]);
    assert_eq!(rows[1].revisions[1].id, 2);
}

/// Runs `query` without a database: the base rows are `rows`, and every
/// later statement is rendered for `dialect` and answered with no rows.
fn statements<R: rupa::core::query::QueryResult>(
    query: rupa::core::query::Query<R>,
    rows: Vec<Vec<Value>>,
    dialect: &dyn rupa::core::dialect::Dialect,
) -> Vec<String> {
    let mut sql = vec![render(query.statement(), dialect)];
    let mut step = query
        .finish(Outcome::Rows(Box::new(ValueRows::new(rows))))
        .expect("decodes");

    while let Step::Then(pending) = step {
        sql.push(render(pending.statement(), dialect));
        step = pending
            .resume(Outcome::Rows(Box::new(ValueRows::new(Vec::new()))))
            .expect("resumes");
    }

    sql
}

fn render(statement: &Statement, dialect: &dyn rupa::core::dialect::Dialect) -> String {
    let rendered = rupa::sql::render(statement, dialect).expect("renders");

    format!("{} -- {:?}", rendered.sql, rendered.params)
}

fn author_row(id: i64) -> Vec<Value> {
    vec![
        Value::I64(id),
        Value::Text(format!("u{id}")),
        Value::I64(id),
        Value::I64(id),
        Value::I64(id),
    ]
}

#[test]
fn rendered_sql() {
    let all = statements(
        authors(),
        vec![author_row(1), author_row(2), author_row(1)],
        &Postgres,
    );
    let none = statements(authors(), Vec::new(), &Postgres);
    let item = vec![Value::I64(1), Value::I64(2), Value::I64(1), Value::I64(2)];
    let pg = statements(select::<History>().all(), vec![item.clone()], &Postgres);
    let sqlite = statements(select::<History>().all(), vec![item], &Sqlite);

    insta::assert_snapshot!([all, none, pg, sqlite].concat().join("\n"));
}

#[test]
fn a_loaded_model_is_refused_where_nothing_runs_its_loads() {
    let decoded = authors().decode(rupa::core::query::Output::Affected(0));

    assert!(select::<Author>().streamed().ensure_runnable().is_ok());
    assert!(matches!(
        decoded,
        Err(ResultError::Load(LoadError::Unloaded))
    ));
}

/// An author by id through a repository: a statement built once, whose
/// rows load their `#[loaded]` fields as any query's do.
#[repository]
pub trait Authors {
    #[query(filter = id == $id)]
    fn author(&self, id: i64) -> Result<Option<Author>, rupa::DatabaseError>;
}

/// [`Authors`], async.
#[repository]
pub trait AsyncAuthors: Send + Sync {
    #[query(filter = id == $id)]
    async fn author(&self, id: i64) -> Result<Option<Author>, rupa::DatabaseError>;
}

fn loaded_bob(author: Result<Option<Author>, rupa::DatabaseError>) -> (usize, bool) {
    let bob = author.expect("runs").expect("bob is there");

    (bob.latest.len(), bob.profile.is_some())
}

#[test]
fn a_repository_lookup_built_once_loads_on_every_path() {
    let db = seeded();
    let repo: &dyn Authors = &AuthorsRepo::new(&db);
    let tx = db.begin().expect("begins");

    let owned = loaded_bob(repo.author(2));
    let borrowed = loaded_bob(repo.tx(&tx).author(2));

    tx.rollback().expect("rolls back");

    assert_eq!(owned, (1, true));
    assert_eq!(borrowed, (1, true));
}

#[test]
fn an_async_repository_lookup_built_once_loads_on_every_path() {
    let db = seeded().into_async();
    let repo: &dyn AsyncAuthors = &AsyncAuthorsRepo::new(&db);

    pollster::block_on(async {
        let tx = db.begin().await.expect("begins");
        let owned = loaded_bob(repo.author(2).await);
        let borrowed = loaded_bob(repo.tx(&tx).author(2).await);

        tx.rollback().await.expect("rolls back");

        assert_eq!(owned, (1, true));
        assert_eq!(borrowed, (1, true));
    });
}

/// Authors through a repository's streamed methods.
#[repository]
pub trait AuthorRows {
    #[query(order_by = id)]
    fn each(&self) -> impl Iterator<Item = Result<Author, rupa::DatabaseError>>;

    #[query(order_by = id, batches = $size)]
    fn in_batches(
        &self,
        size: std::num::NonZeroUsize,
    ) -> impl Iterator<Item = Result<Vec<Author>, rupa::DatabaseError>>;
}

/// [`AuthorRows`], async.
#[repository]
pub trait AsyncAuthorRows: Send + Sync {
    #[query(order_by = id)]
    fn each(&self) -> impl Stream<Item = Result<Author, rupa::DatabaseError>>;
}

fn two() -> std::num::NonZeroUsize {
    std::num::NonZeroUsize::new(2).expect("two is not zero")
}

#[test]
fn a_stream_loads_every_level_of_a_batch_before_it_yields_it() {
    let db = seeded();
    let all = authors().execute(&db).expect("reads every author");
    let rows = authors()
        .streamed()
        .execute(&db)
        .collect::<Result<Vec<_>, _>>()
        .expect("streams the authors");
    let batches = authors()
        .batches(two())
        .execute(&db)
        .collect::<Result<Vec<_>, _>>()
        .expect("streams them in batches");
    let fixed = authors()
        .batched::<1>()
        .execute(&db)
        .map(|batch| batch.map(Batch::into_vec))
        .collect::<Result<Vec<_>, _>>()
        .expect("streams them in batches of one");

    assert_eq!(all.len(), 3);
    assert!(all[2].latest.is_empty() && all[2].profile.is_none());
    assert_eq!(rows, all);
    assert_eq!(batches.iter().map(Vec::len).collect::<Vec<_>>(), [2, 1]);
    assert_eq!(batches.concat(), all);
    assert_eq!(fixed.concat(), all);
}

#[test]
fn a_stream_loads_in_a_transaction_and_through_a_repository() {
    let db = seeded();
    let all = authors().execute(&db).expect("reads every author");
    let repo: &dyn AuthorRows = &AuthorRowsRepo::new(&db);
    let tx = db.begin().expect("begins");
    let in_tx = authors()
        .streamed()
        .execute(&tx)
        .collect::<Result<Vec<_>, _>>()
        .expect("streams in the transaction");
    let borrowed = repo
        .tx(&tx)
        .in_batches(two())
        .collect::<Result<Vec<_>, _>>()
        .expect("streams through the borrowed repository");

    tx.rollback().expect("rolls back");

    let owned = repo
        .each()
        .collect::<Result<Vec<_>, _>>()
        .expect("streams through the repository");

    assert_eq!(in_tx, all);
    assert_eq!(borrowed.concat(), all);
    assert_eq!(owned, all);
}

/// Reads every item of `items`.
async fn drain<T, E>(mut items: impl Stream<Item = Result<T, E>> + Unpin) -> Result<Vec<T>, E> {
    let mut out = Vec::new();

    while let Some(item) =
        std::future::poll_fn(|cx| std::pin::Pin::new(&mut items).poll_next(cx)).await
    {
        out.push(item?);
    }

    Ok(out)
}

#[test]
fn an_async_stream_loads_every_level_too() {
    let db = seeded().into_async();
    let repo: &dyn AsyncAuthorRows = &AsyncAuthorRowsRepo::new(&db);

    pollster::block_on(async {
        let all = authors().execute(&db).await.expect("reads every author");
        let rows = drain(authors().streamed().execute(&db))
            .await
            .expect("streams the authors");
        let batches = drain(authors().batches(two()).execute(&db))
            .await
            .expect("streams them in batches");
        let tx = db.begin().await.expect("begins");
        let borrowed = drain(repo.tx(&tx).each())
            .await
            .expect("streams through the borrowed repository");

        tx.rollback().await.expect("rolls back");

        let owned = drain(repo.each())
            .await
            .expect("streams through the repository");

        assert_eq!(rows, all);
        assert_eq!(batches.concat(), all);
        assert_eq!(borrowed, all);
        assert_eq!(owned, all);
    });
}

/// A driver whose cursor runs nothing beside its rows: the memory backend
/// with every cursor method but `next_row` left to its default.
struct Plain(MemoryDb);

/// [`Plain`]'s cursor.
struct PlainCursor<'c>(<MemoryDb as rupa::sync::Portal>::Cursor<'c>);

impl rupa::core::exec::Engine for Plain {
    type Mode = rupa::core::exec::Immediate;
}

impl rupa::sync::Executor for Plain {
    type Dialect = rupa::core::Memory;
    type Error = rupa_driver_memory::MemoryError;

    fn dialect(&self) -> &rupa::core::Memory {
        self.0.dialect()
    }

    fn execute(
        &self,
        statement: &Statement,
        expect: rupa::core::query::Expect,
    ) -> Result<Outcome, Self::Error> {
        self.0.execute(statement, expect)
    }
}

impl rupa::core::row::RowCursor for PlainCursor<'_> {
    type Error = rupa_driver_memory::MemoryError;

    fn next_row(&mut self) -> Option<Result<&dyn rupa::core::Row, Self::Error>> {
        self.0.next_row()
    }
}

impl rupa::sync::Portal for Plain {
    type Cursor<'c> = PlainCursor<'c>;

    fn cursor<'c>(
        &'c self,
        statement: Statement,
        expect: rupa::core::query::Expect,
        batch: Option<std::num::NonZeroUsize>,
    ) -> Result<PlainCursor<'c>, Self::Error> {
        self.0.cursor(statement, expect, batch).map(PlainCursor)
    }
}

#[test]
fn a_cursor_that_runs_nothing_beside_its_rows_refuses_to_load() {
    let db = Plain(seeded());
    let items = authors().streamed().execute(&db).collect::<Vec<_>>();

    assert_eq!(items.len(), 1, "the refusal is the stream's one item");
    assert!(matches!(
        &items[0],
        Err(rupa_driver_memory::MemoryError::Result(ResultError::Load(
            LoadError::Beside
        )))
    ));
}
