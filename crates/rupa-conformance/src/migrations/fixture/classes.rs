//! Operator-class indexes and typed JSON documents, and the plans that create
//! them.

use rupa::Json;
use rupa::VarChar;
use rupa::migrate::Plan;
use rupa::migrate::postgres::{BtreeGist, Extension, JsonbPathOps, PgPlanExt, TrgmOps};
use rupa::migrate::schema::{Gin, Gist, Hash, IndexKind, Table};

use super::Meta;

/// An article with text for trigram search, and a JSON column in each of its
/// forms: `Json<T>`, `#[column(json)]` and an `Option` of both.
#[derive(Debug, Clone, PartialEq, rupa::Entity)]
#[entity(table = "articles", insert)]
pub struct Article {
    #[id(generated)]
    pub id: i64,
    pub title: String,
    pub slug: VarChar<80>,
    pub rank: i32,
    pub doc: Json<Meta>,
    #[column(json)]
    pub tags: Vec<String>,
    pub old_doc: Option<Json<Meta>>,
    #[column(json)]
    pub old_tags: Option<Vec<String>>,
}

/// Typed insert input for [`Article`]: no id.
#[derive(Debug, Clone, rupa::Insertable)]
#[insertable(entity = Article)]
pub struct NewArticle {
    pub title: String,
    pub slug: VarChar<80>,
    pub rank: i32,
    pub doc: Json<Meta>,
    pub tags: Vec<String>,
    pub old_doc: Option<Json<Meta>>,
    pub old_tags: Option<Vec<String>>,
}

/// Creates the article table alone, which every dialect stores.
pub fn create_articles() -> Plan {
    Plan::new().create_table(Table::of::<Article>())
}

/// The article table with a hash index over a JSON column in each form,
/// `Json<T>` and `#[column(json)]`.
pub fn create_hashed_articles() -> Plan {
    create_articles()
        .create_index(Hash::on("articles_doc_hash", Article::DOC))
        .create_index(Hash::on("articles_tags_hash", Article::TAGS))
}

/// The article table with one index per operator class, without creating
/// the extensions the classes need.
pub fn create_classed_articles_without_extensions() -> Plan {
    with_classed_indexes(create_articles())
}

/// The classed article table after explicitly creating `pg_trgm` and
/// `btree_gist`, as native PostgreSQL steps.
pub fn create_classed_articles() -> Plan {
    with_classed_indexes(
        Plan::new()
            .create_extension(Extension::PG_TRGM)
            .create_extension(Extension::BTREE_GIST)
            .create_table(Table::of::<Article>()),
    )
}

/// `plan` followed by one article index per operator class, and GIN indexes
/// that give each form of a JSON column a class: `jsonb_path_ops` or the default.
fn with_classed_indexes(plan: Plan) -> Plan {
    plan.create_index(Gin::on_with("articles_title_trgm", TrgmOps, Article::TITLE))
        .create_index(Gist::on_with("articles_slug_trgm", TrgmOps, Article::SLUG))
        .create_index(Gist::on_with(
            "articles_rank_gist",
            BtreeGist,
            Article::RANK,
        ))
        .create_index(Gin::on_with(
            "articles_doc_path",
            JsonbPathOps,
            Article::DOC,
        ))
        .create_index(Gin::on("articles_tags", Article::TAGS))
        .create_index(Gin::on("articles_old_doc", Article::OLD_DOC))
        .create_index(Gin::on_with(
            "articles_old_tags_path",
            JsonbPathOps,
            Article::OLD_TAGS,
        ))
}
