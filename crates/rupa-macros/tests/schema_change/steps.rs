//! Tables, indexes, constraints, SQL and transactions.

use rupa::VarChar;
use rupa::core::Reference;
use rupa::core::ir::TableRef;
use rupa::migrate::Plan;
use rupa::migrate::schema::{
    ColumnDef, ColumnDefault, ForeignKey, Index, IndexColumn, ReferentialAction, Table, Unique,
};

use crate::support::{Written, assert_same, info};

const TAGS: TableRef = TableRef::new("tags");
const NOTES: TableRef = TableRef::with_schema("app", "notes");

rupa::schema_change! {
    /// The tags of notes.
    pub CreateTags;

    up {
        #[comment = "One row per note and label"]
        create_table "tags" {
            #[id(generated)] id: i64,
            #[column(references = "app"."notes"."id", on_delete = cascade)] note_id: i64,
            #[comment = "Shown in lists"] label: VarChar<64>,
            #[column(default = now)] created_at: chrono::NaiveDateTime,
            #[column(default = verbatim("CURRENT_TIMESTAMP"))] raw_at: chrono::NaiveDateTime,
        }
        create_unique_index "tags_note_label" on "tags" (note_id, label);
        create_index "tags_label" on "tags" (label);
    }

    down { drop_table "tags"; }
}

rupa::schema_change! {
    AlterNotes;

    up {
        #[comment = "Texts"]
        alter_table "app"."notes" {
            add slug: Option<String>;
            #[column(name = "Kind", default = "0")] add kind: i16;
            rename body to content;
            drop "old text";
        }
        add_unique "notes_slug" on "app"."notes" (slug, "Kind");
        drop_index "notes_old" on "app"."notes";
        rename_table "app"."notes" to "texts";
        sql "UPDATE app.texts SET slug = lower(content)";
    }
}

rupa::schema_change! {
    Shift;

    up {
        sql "SELECT 1";
        transaction {
            sql "SELECT 2";
            drop_table "tags";
        }
        sql "SELECT 3";
        sql "SELECT 4";
    }
}

rupa::schema_change! {
    PairedKey;

    up {
        create_table "pairs" { #[id] a: i64, #[id] b: i32 }
    }
}

info!(CreateTags, AlterNotes, Shift, PairedKey);

const fn column(name: &'static str) -> IndexColumn {
    IndexColumn::untyped(name)
}

#[test]
fn a_table_with_keys_defaults_and_comments() {
    let table = Table::at(TAGS)
        .column(ColumnDef::typed::<i64>("id").identity())
        .column(ColumnDef::typed::<i64>("note_id"))
        .column(ColumnDef::typed::<VarChar<64>>("label").comment("Shown in lists"))
        .column(ColumnDef::typed::<chrono::NaiveDateTime>("created_at").default(ColumnDefault::Now))
        .column(
            ColumnDef::typed::<chrono::NaiveDateTime>("raw_at")
                .default(ColumnDefault::Verbatim("CURRENT_TIMESTAMP")),
        )
        .primary_key(["id"])
        .foreign_key(
            ForeignKey::new(
                ["note_id"],
                Reference {
                    table: NOTES,
                    columns: &["id"],
                },
            )
            .on_delete(ReferentialAction::Cascade),
        )
        .comment("One row per note and label");
    let up = Plan::new()
        .create_table(table)
        .create_index(
            Index::new(
                "tags_note_label",
                TAGS,
                [column("note_id"), column("label")],
            )
            .unique(),
        )
        .create_index(Index::new("tags_label", TAGS, [column("label")]));

    assert_same(
        CreateTags,
        Written::new(up).down(Plan::new().drop_table(TAGS)),
    );
}

#[test]
fn a_table_is_altered_one_operation_per_change() {
    let up = Plan::new()
        .comment_table(NOTES, Some("Texts"))
        .add_column_to(NOTES, ColumnDef::typed::<Option<String>>("slug"))
        .add_column_to(
            NOTES,
            ColumnDef::typed::<i16>("Kind").default(ColumnDefault::Sql("0")),
        )
        .rename_column(NOTES, "body", "content")
        .drop_column(NOTES, "old text")
        .add_constraint(
            NOTES,
            Unique::new("notes_slug", [column("slug"), column("Kind")]),
        )
        .drop_index(NOTES, "notes_old")
        .rename_table(NOTES, "texts")
        .sql("UPDATE app.texts SET slug = lower(content)");

    assert_same(AlterNotes, Written::new(up));
}

#[test]
fn a_transaction_commits_apart_from_the_steps_around_it() {
    let up = Plan::new()
        .sql("SELECT 1")
        .commit()
        .sql("SELECT 2")
        .drop_table(TAGS)
        .commit()
        .sql("SELECT 3")
        .sql("SELECT 4");

    assert_same(Shift, Written::new(up));
}

#[test]
fn several_ids_are_one_primary_key() {
    let table = Table::named("pairs")
        .column(ColumnDef::typed::<i64>("a"))
        .column(ColumnDef::typed::<i32>("b"))
        .primary_key(["a", "b"]);

    assert_same(PairedKey, Written::new(Plan::new().create_table(table)));
}
