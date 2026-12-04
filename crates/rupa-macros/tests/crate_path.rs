//! `crate = path` on every macro besides the derives and `#[repository]`:
//! `#[query]`, `on!` and `table!` whose generated code names `rupa-core`
//! directly instead of the facade (#110).

use rupa::Postgres;
use rupa::prelude::*;
use rupa_driver_memory::MemoryDb;

/// A row whose derives name `rupa-core` directly.
#[derive(Debug, Clone, PartialEq, Entity, Insertable)]
#[rupa(crate = rupa::core)]
#[entity(table = "labels", insert)]
pub struct Label {
    #[id]
    id: i64,
    name: String,
    color: String,
}

#[query(crate = rupa::core, filter = color == $color, order_by = id)]
fn colored(color: &str) -> Vec<Label>;

#[query(crate = rupa::core, sql = "SELECT id, name, color FROM labels WHERE name = $name")]
fn named(name: &str) -> Option<Label>;

rupa::table!(
    #[rupa(crate = rupa::core)]
    Tags = "tags" {
        #[id]
        id: i64,
        #[column(references = Label)]
        label_id: i64,
    }
);

rupa::table!(
    /// A table that is also read.
    #[rupa(crate = rupa::core)]
    #[derive(Debug, Clone, PartialEq)]
    Notes = "notes" as NoteRow {
        /// The key.
        #[id]
        id: i64,
        #[column(name = "body_text")]
        body: String,
    }
);

fn label(id: i64, name: &str, color: &str) -> Label {
    Label {
        id,
        name: name.into(),
        color: color.into(),
    }
}

fn sql<R>(q: &Query<R>) -> String {
    rupa_sql::render_query(q, &Postgres).expect("render").sql
}

#[test]
fn core_rooted_queries_run() {
    let mut db = MemoryDb::new();

    db.register::<Label>();
    insert::<Label>()
        .values(&[
            label(1, "bug", "red"),
            label(2, "docs", "blue"),
            label(3, "ux", "red"),
        ])
        .affected()
        .execute(&db)
        .expect("insert runs");

    let red = colored("red").execute(&db).expect("colored runs");

    assert_eq!(red.iter().map(|l| l.id).collect::<Vec<_>>(), [1, 3]);
    assert!(sql(&named("docs")).contains("WHERE name = $1"));
}

#[test]
fn a_core_rooted_join_condition_renders() {
    let q = select::<NoteRow>()
        .inner_join_on::<Label>(rupa::on!(
            #[rupa(crate = rupa::core)]
            Label::id
                == NoteRow::id
        ))
        .filter(rupa::on!(
            #[rupa(crate = rupa::core)]
            Label::color
                == "red"
        ))
        .all();
    let sql = sql(&q);

    assert!(sql.contains(r#"ON "t1"."id" = "t0"."id""#), "{sql}");
    assert!(sql.contains(r#"WHERE "t1"."color" = $1"#), "{sql}");
}

#[test]
fn core_rooted_tables_declare_handles_and_rows() {
    let mut db = MemoryDb::new();
    let row = NoteRow {
        id: 7,
        body: "hello".into(),
    };

    db.register::<NoteRow>();
    insert::<NoteRow>()
        .values(std::slice::from_ref(&row))
        .affected()
        .execute(&db)
        .expect("insert runs");

    let found = select::<Notes>()
        .filter(Notes::ID.eq(7))
        .all()
        .execute(&db)
        .expect("select runs");

    assert_eq!(Tags::LABEL_ID.name(), "label_id");
    assert_eq!(Notes::BODY.name(), "body_text");
    assert_eq!(found, [row]);
}
