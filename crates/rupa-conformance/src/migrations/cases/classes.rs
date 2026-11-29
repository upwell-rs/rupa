use rupa::Json;
use rupa::migrate::{Engine, Planned, ValidationError};
use rupa::prelude::*;
use rupa::sql::{IndexRefusal, SchemaError};
use rupa::{DialectId, VarChar, insert, select};

use super::support::{dialect, planned, refused_at_preflight, validation_refusal};
use super::{Harness, Session, catalog};
use crate::migrations::fixture::{
    Article, Meta, NewArticle, Plans, create_articles, create_classed_articles,
    create_classed_articles_without_extensions,
};

/// 1 when PostgreSQL plans `query` through the index `index` with
/// sequential scans disabled, 0 otherwise.
const USES_INDEX: &str = r#"
CREATE FUNCTION uses_index(query text, index text) RETURNS bigint
LANGUAGE plpgsql SET enable_seqscan = off AS $body$
DECLARE
    line text;
BEGIN
    FOR line IN EXECUTE 'EXPLAIN ' || query LOOP
        IF position(index IN line) > 0 THEN
            RETURN 1;
        END IF;
    END LOOP;

    RETURN 0;
END
$body$;
"#;

fn articles() -> [NewArticle; 3] {
    let article = |title: &str, slug: &str, rank, tags: &[&str]| NewArticle {
        title: title.into(),
        slug: VarChar::new(slug).expect("short slug"),
        rank,
        doc: Json(Meta {
            tags: tags.iter().map(|tag| tag.to_string()).collect(),
        }),
        tags: tags.iter().map(|tag| tag.to_string()).collect(),
    };

    [
        article("hello world", "hello-world", 1, &["a", "b"]),
        article("yellow paint", "yellow-paint", 2, &["b"]),
        article("quiet", "quiet", 3, &[]),
    ]
}

fn insert_articles<H: Harness>(h: &H) {
    let session = h.connect();
    let inserted = wait!(
        h,
        insert::<Article>()
            .values(&articles())
            .affected()
            .execute(&session)
    )
    .expect("articles bind");

    assert_eq!(inserted, 3);
}

/// A typed JSON document round-trips through an entity on every dialect, in
/// a table the plan created.
pub(super) fn case_typed_json_round_trips_through_a_planned_table<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), create_articles))];

    wait!(h, h.connect().apply(&catalog(&entries))).expect("the article table applies");
    insert_articles(h);

    let session = h.connect();
    let found = wait!(
        h,
        select::<Article>()
            .order_by(Article::ID.asc())
            .all()
            .execute(&session)
    )
    .expect("articles decode");

    assert!(
        found
            .iter()
            .map(|a| &a.doc)
            .eq(articles().iter().map(|a| &a.doc)),
        "{found:?}"
    );
    assert_eq!(found[0].tags, ["a", "b"]);
}

/// With `pg_trgm` and `btree_gist` created by the plan's native PostgreSQL
/// steps, trigram, scalar GiST and `jsonb_path_ops` indexes apply on
/// PostgreSQL and serve the queries they are for. Other engines refuse the
/// native steps, offline (`validate --engine`) and at preflight, before
/// anything is created.
pub(super) fn case_operator_class_indexes_apply_and_serve_queries<H: Harness>(h: &mut H) {
    let entries = [Planned(Plans(planned::<H>("1"), create_classed_articles))];
    let session = dialect(h);

    if session != DialectId::Postgres {
        let engine = match session {
            DialectId::MySql => Engine::MySql,
            _ => Engine::Sqlite,
        };
        let refused = |error: &ValidationError| {
            matches!(
                error,
                ValidationError::Native { engine: Engine::Postgres, dialect }
                    if *dialect == session
            )
        };
        let offline = catalog(&entries)
            .validate(engine)
            .expect_err("validate refuses PostgreSQL steps");
        let run = validation_refusal(wait!(h, h.connect().apply(&catalog(&entries))));

        assert!(refused(&offline), "{offline:?}");
        assert!(refused(&run), "{run:?}");
        assert!(!h.table_exists("_rupa_migrations"));
        assert!(!h.table_exists("articles"));

        return;
    }

    wait!(h, h.connect().apply(&catalog(&entries))).expect("classed indexes apply");
    insert_articles(h);
    h.execute(USES_INDEX);

    for (filter, index, rows) in [
        ("title LIKE '%ello%'", "articles_title_trgm", 2),
        ("slug LIKE '%ell%'", "articles_slug_trgm", 2),
        ("rank = 2", "articles_rank_gist", 1),
        (r#"doc @> '{"tags": ["b"]}'"#, "articles_doc_path", 2),
        ("tags ? 'a'", "articles_tags", 1),
    ] {
        let query = format!("SELECT id FROM articles WHERE {filter}");

        assert_eq!(
            h.count(&format!("SELECT count(*) FROM articles WHERE {filter}")),
            rows,
            "{filter}"
        );
        assert_eq!(
            h.count(&format!(
                "SELECT uses_index('{}', '{index}')",
                query.replace('\'', "''")
            )),
            1,
            "{filter} is served by {index}"
        );
    }
}

/// rupa never installs an extension on its own: without the plan's
/// extension steps, PostgreSQL rejects the trigram class when the migration
/// runs and nothing is kept. Other dialects refuse the GIN kind at preflight.
pub(super) fn case_operator_classes_need_the_plan_to_create_their_extension<H: Harness>(h: &mut H) {
    if dialect(h) != DialectId::Postgres {
        let error = refused_at_preflight(h, create_classed_articles_without_extensions);

        assert!(
            matches!(
                error,
                SchemaError::Index {
                    index: "articles_title_trgm",
                    reason: IndexRefusal::Kind { kind: "gin", .. },
                    ..
                }
            ),
            "{error:?}"
        );
        assert!(!h.table_exists("articles"));

        return;
    }

    let entries = [Planned(Plans(
        planned::<H>("1"),
        create_classed_articles_without_extensions,
    ))];
    let result = wait!(h, h.connect().apply(&catalog(&entries)));

    assert!(result.is_err(), "gin_trgm_ops needs pg_trgm");
    assert!(!h.table_exists("articles"));
    assert_eq!(
        h.count("SELECT count(*) FROM pg_extension WHERE extname = 'pg_trgm'"),
        0
    );
}
