//! Models with type parameters: a column field read as any type its
//! column decodes into, a joined field of any part over the same table,
//! and `#[loaded]` children of any part over theirs. A repository returns
//! a generic model at a concrete type, built once like any other.

use rupa::core::model::Part;

use super::*;

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "writers", insert)]
pub struct Writer {
    #[id]
    id: i64,
    name: String,
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "articles", insert)]
pub struct Article {
    #[id]
    id: i64,
    #[column(references = Writer, relation = writer)]
    writer_id: i64,
    title: String,
    #[column(references = Writer, relation = editor)]
    editor_id: Option<i64>,
}

#[derive(Debug, Clone, PartialEq, Entity)]
#[entity(table = "remarks", insert)]
pub struct Remark {
    #[id]
    id: i64,
    #[column(references = Article)]
    article_id: i64,
    body: String,
}

/// An article's title, read as its column's type or an `Option` of it.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Article)]
pub struct Titled<T> {
    id: i64,
    title: T,
}

/// An article and its writer's name, read from a global join.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Article, inner_join = Writer via Article::writer)]
pub struct Bylined<N> {
    id: i64,
    #[from(Writer::name)]
    by: N,
}

/// A writer's name alone.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Writer)]
pub struct Pen {
    name: String,
}

/// An article with its writer and editor as any part over `Writer`.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Article)]
pub struct Credited<W>
where
    W: Part<Base = Writer>,
{
    title: String,
    #[inner_join(via = Article::writer)]
    writer: W,
    #[left_join(via = Article::editor)]
    editor: Option<W>,
}

/// An article with its remarks, as any part over `Remark`.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Article)]
pub struct Discussed<R>
where
    R: Part<Base = Remark>,
{
    id: i64,
    #[loaded(order_by = id)]
    remarks: Vec<R>,
}

/// A remark's body alone.
#[derive(Debug, Clone, PartialEq, Model)]
#[model(entity = Remark)]
pub struct Said {
    body: String,
}

#[repository]
pub trait Articles {
    #[query(order_by = id)]
    fn titles(&self) -> Result<Vec<Titled<String>>, rupa::DatabaseError>;

    #[query(order_by = Article::id)]
    fn credits(&self) -> Result<Vec<Credited<Pen>>, rupa::DatabaseError>;
}

fn articles_db() -> MemoryDb {
    let mut db = MemoryDb::new();

    db.register::<Writer>();
    db.register::<Article>();
    db.register::<Remark>();
    insert::<Writer>()
        .values(&[
            Writer {
                id: 1,
                name: "ada".into(),
            },
            Writer {
                id: 2,
                name: "bob".into(),
            },
        ])
        .affected()
        .execute(&db)
        .expect("writers inserted");
    insert::<Article>()
        .values(&[
            Article {
                id: 10,
                writer_id: 1,
                title: "first".into(),
                editor_id: Some(2),
            },
            Article {
                id: 11,
                writer_id: 2,
                title: "second".into(),
                editor_id: None,
            },
        ])
        .affected()
        .execute(&db)
        .expect("articles inserted");
    insert::<Remark>()
        .values(&[(1, 10, "nice"), (2, 10, "agreed"), (3, 11, "hm")].map(
            |(id, article_id, body)| Remark {
                id,
                article_id,
                body: body.into(),
            },
        ))
        .affected()
        .execute(&db)
        .expect("remarks inserted");

    db
}

fn pen(name: &str) -> Pen {
    Pen { name: name.into() }
}

#[test]
fn a_generic_column_field_reads_as_its_type_or_an_option() {
    let db = articles_db();

    let owned = Titled::<String>::select()
        .filter(|t| t.title.eq("first"))
        .all()
        .execute(&db)
        .expect("select runs");
    let optional = Titled::<Option<String>>::select()
        .order_by(|t| t.id.asc())
        .all()
        .execute(&db)
        .expect("select runs");
    let bylines = Bylined::<String>::select()
        .order_by(|b| b.id.asc())
        .all()
        .execute(&db)
        .expect("select runs");

    assert_eq!(
        owned,
        [Titled {
            id: 10,
            title: String::from("first")
        }]
    );
    assert_eq!(
        optional
            .iter()
            .map(|t| t.title.as_deref())
            .collect::<Vec<_>>(),
        [Some("first"), Some("second")]
    );
    assert_eq!(
        bylines,
        [(10, "ada"), (11, "bob")].map(|(id, by)| Bylined { id, by: by.into() })
    );
}

#[test]
fn a_generic_joined_field_reads_any_part_over_its_table() {
    let db = articles_db();

    let pens = Credited::<Pen>::select()
        .order_by(|c| c.title.asc())
        .all()
        .execute(&db)
        .expect("select runs");
    let writers = Credited::<Writer>::select()
        .filter(|c| c.writer.name.eq("ada"))
        .all()
        .execute(&db)
        .expect("select runs");

    assert_eq!(
        pens,
        [
            Credited {
                title: "first".into(),
                writer: pen("ada"),
                editor: Some(pen("bob")),
            },
            Credited {
                title: "second".into(),
                writer: pen("bob"),
                editor: None,
            },
        ]
    );
    assert_eq!(writers.len(), 1);
    assert_eq!(writers[0].editor.as_ref().map(|w| w.id), Some(2));
}

#[test]
fn a_generic_loaded_field_loads_any_part_over_its_children() {
    let db = articles_db();

    let said = Discussed::<Said>::select()
        .order_by(|d| d.id.asc())
        .all()
        .execute(&db)
        .expect("select runs");
    let remarks = Discussed::<Remark>::select()
        .order_by(|d| d.id.asc())
        .all()
        .execute(&db)
        .expect("select runs");

    assert_eq!(
        said.iter()
            .map(|d| d
                .remarks
                .iter()
                .map(|r| r.body.as_str())
                .collect::<Vec<_>>())
            .collect::<Vec<_>>(),
        [vec!["nice", "agreed"], vec!["hm"]]
    );
    assert_eq!(remarks[0].remarks[1].id, 2);
}

#[test]
fn a_repository_returns_generic_models_at_their_concrete_types() {
    let db = articles_db();
    let repo = ArticlesRepo::new(&db);

    let titles = repo.titles().expect("titles run");
    let credits = repo.credits().expect("credits run");
    let statics = <dyn Articles>::__rupa_statics()
        .iter()
        .map(|(method, _)| *method)
        .collect::<Vec<_>>();

    assert_eq!(
        titles.iter().map(|t| t.title.as_str()).collect::<Vec<_>>(),
        ["first", "second"]
    );
    assert_eq!(credits[0].editor, Some(pen("bob")));
    assert_eq!(statics, ["titles", "credits"]);
}

#[test]
fn verify_renders_the_generic_models_for_every_dialect() {
    rupa::verify!(Articles);
}
