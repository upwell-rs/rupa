//! `schema_change!`: the build script reads the plan the macro makes, and
//! what a migration says of the generated code reaches it in every mode.

use rupa_migrate::{Checksum, DatabaseSchema, EntityAttributes, MigrationInfo, PlannedMigration};

use super::history::{Step, catalog, first, planned, second};
use super::warning::Warning;
use super::*;

#[path = "../../../tests/changes/0002_create_labels.rs"]
mod create_labels;
#[path = "../../../tests/changes/0001_every_step.rs"]
mod every_step;
#[path = "../../../tests/changes/0003_rename_labels.rs"]
mod rename_labels;

use create_labels::CreateLabels;
use every_step::EveryStep;
use rename_labels::RenameLabels;

const EVERY_STEP: &str = include_str!("../../../tests/changes/0001_every_step.rs");
const CREATE_LABELS: &str = include_str!("../../../tests/changes/0002_create_labels.rs");
const RENAME_LABELS: &str = include_str!("../../../tests/changes/0003_rename_labels.rs");

const ENGINES: [Engine; 3] = [Engine::Postgres, Engine::MySql, Engine::Sqlite];

/// Gives the migrations the metadata a generated catalog does.
macro_rules! info {
    ($($migration:ty),+) => {
        $(impl MigrationInfo for $migration {
            fn info(&self) -> &'static rupa_migrate::Metadata {
                first()
            }
        })+
    };
}

info!(EveryStep, CreateLabels, RenameLabels);

/// The change in `source`, as a build script reads it.
fn read(source: &str) -> Lowered {
    let file = syn::parse_file(source).expect("valid Rust");
    let change = rupa_schema_syntax::find(&file)
        .expect("a valid change")
        .expect("one change");

    lower(&change).expect("every step is known")
}

/// The two migrations of the labels, as another crate's catalog has them.
fn steps() -> [Step; 2] {
    [
        planned(first(), || CreateLabels.plan()).saying(CreateLabels::ENTITY_ATTRIBUTES),
        planned(second(), || RenameLabels.plan()).saying(RenameLabels::ENTITY_ATTRIBUTES),
    ]
}

fn checksums(step: Step) -> Vec<Checksum> {
    let steps = [step];
    let catalog = catalog(&steps);
    let entry = catalog.entries().next().expect("one migration");

    [
        rupa::DialectId::Postgres,
        rupa::DialectId::MySql,
        rupa::DialectId::Sqlite,
    ]
    .map(|dialect| entry.checksum_for(dialect))
    .to_vec()
}

/// The types of the labels' migrations, read as the crate's own.
fn from_files(options: &SchemaOptions) -> String {
    let changes = [read(CREATE_LABELS), read(RENAME_LABELS)];

    from_changes(&changes, options, &mut Vec::new()).expect("generates")
}

fn from_changes(
    changes: &[Lowered],
    options: &SchemaOptions,
    warnings: &mut Vec<Warning>,
) -> Result<String, SchemaError> {
    let version = rupa_migrate::VersionScheme::Numbered
        .parse("1")
        .expect("a version");
    let history: Vec<Migration<'_>> = changes
        .iter()
        .map(|change| Migration {
            version,
            kind: rupa_migrate::MigrationKind::Incremental,
            name: "a change".into(),
            body: MigrationBody::Steps(&change.plan, &change.attributes, &change.places),
        })
        .collect();

    from_history(&history, options, warnings)
}

/// The database the labels' migrations leave on `engine`.
fn migrated(engine: Engine) -> DatabaseSchema {
    let mut folder = rupa_migrate::Folder::new(engine);

    for change in [read(CREATE_LABELS), read(RENAME_LABELS)] {
        folder
            .plan_with("a change", &change.plan, &change.attributes)
            .expect("folds");
    }

    folder.finish()
}

/// The types of `schema`, with what the catalog says, and the warnings.
fn from_database(schema: DatabaseSchema) -> (String, Vec<Warning>) {
    let steps = steps();
    let generated = Migrations::from_database("primary", schema).attributes_from(&catalog(&steps));
    let source = generated.generate(&mut Vec::new()).expect("generates");

    (source, generated.warnings().to_vec())
}

#[track_caller]
fn assert_contains(source: &str, expected: &[&str]) {
    for part in expected {
        assert!(source.contains(part), "missing {part:?} in:\n{source}");
    }
}

#[test]
fn the_build_script_reads_the_plan_the_macro_makes() {
    fn assert_same(
        source: &str,
        change: impl PlannedMigration,
        attributes: &'static [EntityAttributes],
    ) {
        let read = read(source);

        assert_eq!(read.plan, change.plan());
        assert_eq!(read.places.len(), read.plan.operations().len());
        assert_eq!(read.attributes, attributes);
    }

    assert_same(EVERY_STEP, EveryStep, EveryStep::ENTITY_ATTRIBUTES);
    assert_same(CREATE_LABELS, CreateLabels, CreateLabels::ENTITY_ATTRIBUTES);
    assert_same(RENAME_LABELS, RenameLabels, RenameLabels::ENTITY_ATTRIBUTES);
}

#[test]
fn attributes_are_no_part_of_the_checksum() {
    let [said, _] = steps();

    assert_eq!(
        checksums(said),
        checksums(planned(first(), || CreateLabels.plan()))
    );
}

#[test]
fn attributes_reach_the_entity_in_every_mode_and_follow_a_rename() {
    for engine in ENGINES {
        let options = SchemaOptions::new(engine);
        let steps = steps();
        let from_catalog = history::from_catalog(&steps, options.clone()).expect("generates");
        let (from_database, warnings) = from_database(migrated(engine));

        assert_eq!(warnings, [], "{engine:?}");

        for source in [from_files(&options), from_catalog, from_database] {
            assert_contains(
                &source,
                &[
                    "#[doc = \" Labels attached to notes.\"]\n#[doc = \"\"]\n",
                    "__rupa::Entity, serde::Serialize, std::hash::Hash)]\n",
                    "#[entity(table = \"tags\", get, insert)]\n\
                     #[doc(alias = \"Sticker\")]\n\
                     #[serde(rename_all = \"camelCase\")]\npub struct Tags {\n",
                    "    #[serde(rename = \"text\")]\n    pub name: ",
                    "    #[serde(skip)]\n    pub slug: ",
                    "    #[doc(hidden)]\n    pub kind: ",
                    "    #[doc = \" What it says.\"]\n    #[doc = \"\"]\n",
                    "#[doc = \" How a label is shown.\"]\n#[doc = \"\"]\n",
                    "#[serde(rename_all = \"lowercase\")]\npub enum LabelKind {\n    \
                     #[doc = \" As it is.\"]\n",
                    "    #[serde(rename = \"flat\")]\n    Plain,\n",
                ],
            );
            assert!(!source.contains("gone"), "a dropped column: {source}");
        }
    }
}

#[test]
fn a_stored_comment_follows_the_documentation() {
    assert_contains(
        &from_files(&SchemaOptions::new(Engine::Postgres)),
        &[
            "#[doc = \" Labels attached to notes.\"]\n#[doc = \"\"]\n\
             #[doc = \" One row per label\"]\n#[doc = \"\"]\n",
            "    #[doc = \" What it says.\"]\n    #[doc = \"\"]\n    \
             #[doc = \" Shown in lists\"]\n",
        ],
    );
}

#[test]
fn attributes_of_a_composite_reach_its_struct() {
    let change = read(
        r#"rupa::schema_change! {
            CreatePlaces;

            up {
                /// Where someone lives.
                #[derive(Eq)]
                #[serde(default)]
                create_type "place" struct Place {
                    /// With its number.
                    #[serde(rename = "s")]
                    street: Option<String>,
                }
            }
        }"#,
    );
    let source = from_changes(
        &[change],
        &SchemaOptions::new(Engine::Postgres),
        &mut Vec::new(),
    )
    .expect("generates");

    assert_contains(
        &source,
        &[
            "#[doc = \" Where someone lives.\"]\n",
            "::std::cmp::PartialEq, Eq)]\n",
            "#[serde(default)]\npub struct Place {\n    #[doc = \" With its number.\"]\n",
            "    #[serde(rename = \"s\")]\n    pub street: ",
        ],
    );
}

#[test]
fn options_come_after_the_migrations_and_win() {
    let table = TableOptions::new()
        .capabilities(Capabilities::DELETE)
        .derive("serde::Serialize")
        .attribute("#[serde(deny_unknown_fields)]");
    let options = SchemaOptions::new(Engine::Sqlite)
        .derive("Eq")
        .capabilities(Capabilities::NONE)
        .table("tags", table);

    assert_contains(
        &from_files(&options),
        &[
            "__rupa::Entity, Eq, serde::Serialize, std::hash::Hash)]\n",
            "#[entity(table = \"tags\", delete)]\n#[doc(alias = \"Sticker\")]\n\
             #[serde(rename_all = \"camelCase\")]\n\
             #[serde(deny_unknown_fields)]\n",
        ],
    );
}

#[test]
fn a_marker_takes_documentation_but_no_attributes() {
    let source = |attribute: &str| {
        format!(
            "rupa::schema_change! {{ Log; up {{ {attribute} create_table \"log\" {{ at: i64 }} }} }}"
        )
    };
    let generate = |attribute: &str| {
        from_changes(
            &[read(&source(attribute))],
            &SchemaOptions::new(Engine::Sqlite),
            &mut Vec::new(),
        )
    };
    let documented = generate("/// What happened.\n").expect("a marker has rustdoc");

    assert_contains(&documented, &["#[doc = \" What happened.\"]"]);

    for attribute in ["#[derive(Hash)]", "#[serde(default)]", "#[entity(get)]"] {
        let error = generate(attribute).expect_err("a marker takes none");

        assert!(
            matches!(&error, SchemaError::Marker(table) if table == "log"),
            "{attribute}: {error}"
        );
    }
}

#[test]
fn attributes_of_what_the_database_lacks_are_a_warning() {
    let mut schema = migrated(Engine::Postgres);
    let gone = |item: &str| Warning::AttributesGone {
        item: item.to_owned(),
    };

    schema.tables[0]
        .columns
        .retain(|column| column.name != "slug");

    let (source, warnings) = from_database(schema);

    assert_eq!(warnings, [gone("tags.slug")]);
    assert_contains(&source, &["#[serde(rename = \"text\")]"]);

    let (_, warnings) = from_database(DatabaseSchema::new(Engine::Postgres));

    for item in ["tags", "tags.name", "label_kind", "label_kind.Plain"] {
        assert!(warnings.contains(&gone(item)), "{item}: {warnings:?}");
    }
}

#[test]
fn an_attribute_that_cannot_be_read_names_where_it_is_from() {
    const BROKEN: &[EntityAttributes] = &[EntityAttributes::new(
        2,
        rupa_migrate::AttributeTarget::Table(rupa::core::ir::TableRef::new("orders")),
    )
    .attributes(&["derive(Hash)"])];

    let steps = [planned(first(), history::create).saying(BROKEN)];
    let error = history::from_catalog(&steps, SchemaOptions::new(Engine::Sqlite))
        .expect_err("it is no attribute");

    assert!(
        matches!(
            &error,
            Error::Schema(SchemaError::Option {
                option: "MigrationInfo::entity_attributes",
                expected: Expected::Attribute,
                ..
            })
        ),
        "{error}"
    );
}
