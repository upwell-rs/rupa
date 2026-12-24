//! What migrations say of the generated code: it adds up, follows renames,
//! goes with what is dropped, and outlives a snapshot.

use rupa_core::custom::{CustomType, TypeName};
use rupa_core::schema::{TypeChange, TypeKind, TypeRef};

use super::checked::catalog;
use super::*;
use crate::fixtures::{Fixture, metadata};
use crate::{
    AttributeTarget, CoveredBody, DeclaredAttributes, DeclaredItem, EntityAttributes, FoldError,
    MigrationKind,
};

const USERS: TableRef = TableRef::new("users");

const STATUS: TypeRef = TypeRef::named("status");

static ENUM: CustomType =
    CustomType::enumeration(&["new", "open"]).named(TypeName::new(None, "status", r#""status""#));

/// Said of `authors` and its `name` once the table is there.
const CREATED: &[EntityAttributes] = &[
    EntityAttributes::new(1, AttributeTarget::Table(AUTHORS))
        .docs("Who writes.")
        .attributes(&["#[derive(Eq)]"]),
    EntityAttributes::new(1, column(AUTHORS, "name")).attributes(&["#[serde(skip)]"]),
];

const fn column(table: TableRef, column: &'static str) -> AttributeTarget {
    AttributeTarget::Column { table, column }
}

fn created() -> Plan {
    Plan::new().create_table(authors())
}

/// Each of `said` on one line: what it is of, its docs and its attributes.
fn lines(said: Vec<DeclaredAttributes>) -> Vec<String> {
    said.into_iter()
        .map(|own| {
            let kind = match own.of {
                DeclaredItem::Table => "table",
                DeclaredItem::Type => "type",
            };
            let member = own.member.map(|own| format!(".{own}")).unwrap_or_default();

            format!(
                "{kind} {}{member}: {}; {}",
                own.name,
                own.docs.unwrap_or_default(),
                own.attributes.join(" ")
            )
        })
        .collect()
}

/// What `plans` with their attributes leave said on `engine`.
fn said(engine: Engine, plans: &[(Plan, &[EntityAttributes])]) -> Result<Vec<String>, FoldError> {
    let mut folder = Folder::new(engine);

    for (index, (plan, attributes)) in plans.iter().enumerate() {
        folder.plan_with(&(index + 1).to_string(), plan, attributes)?;
    }

    Ok(lines(folder.take_declared_attributes()))
}

#[test]
fn attributes_add_up_and_follow_renames() {
    let more: &[_] = &[
        EntityAttributes::new(1, AttributeTarget::Table(USERS)).attributes(&["#[derive(Hash)]"])
    ];
    let renamed = Plan::new()
        .rename_table(AUTHORS, "users")
        .rename_column(USERS, "name", "title");

    for engine in Engine::ALL {
        assert_eq!(
            said(engine, &[(created(), CREATED), (renamed.clone(), more)]).expect("the plans fold"),
            [
                "table users: Who writes.; #[derive(Eq)] #[derive(Hash)]",
                "table users.title: ; #[serde(skip)]",
            ]
        );
    }
}

#[test]
fn attributes_go_with_what_is_dropped() {
    let column = Plan::new().drop_column(AUTHORS, "name");
    let table = Plan::new().drop_table(AUTHORS);
    let left = said(Engine::Sqlite, &[(created(), CREATED), (column, &[])]);

    assert_eq!(
        left.expect("the plans fold"),
        ["table authors: Who writes.; #[derive(Eq)]"]
    );
    assert!(
        said(
            Engine::Sqlite,
            &[(created(), CREATED), (table, &[]), (created(), &[])]
        )
        .expect("the plans fold")
        .is_empty()
    );
}

#[test]
fn a_table_made_again_in_one_migration_keeps_its_attributes() {
    let copy = TableRef::new("copy");
    let again = Plan::new()
        .create_table(Table::at(copy).column(ColumnDef::new("name", ColumnType::Text)))
        .drop_table(AUTHORS)
        .rename_table(copy, "authors");

    assert_eq!(
        said(Engine::Sqlite, &[(created(), CREATED), (again, &[])]).expect("the plans fold"),
        [
            "table authors: Who writes.; #[derive(Eq)]",
            "table authors.name: ; #[serde(skip)]",
        ]
    );
}

#[test]
fn an_enum_and_its_labels_keep_theirs() {
    let given: &[_] = &[
        EntityAttributes::new(1, AttributeTarget::Type(STATUS)).docs("How far it is."),
        EntityAttributes::new(
            1,
            AttributeTarget::Member {
                ty: STATUS,
                member: "new",
            },
        )
        .attributes(&["#[serde(other)]"]),
    ];
    let renamed = Plan::new()
        .alter_type(
            STATUS,
            TypeChange::RenameValue {
                from: "new",
                to: "fresh",
            },
        )
        .rename_type(STATUS, TypeKind::Enum, "state");

    for engine in Engine::ALL {
        assert_eq!(
            said(
                engine,
                &[
                    (Plan::new().create_type(&ENUM), given),
                    (renamed.clone(), &[])
                ]
            )
            .expect("the plans fold"),
            [
                "type state: How far it is.; ",
                "type state.fresh: ; #[serde(other)]",
            ]
        );
    }
}

#[test]
fn attributes_of_what_no_migration_made_are_refused() {
    for target in [
        AttributeTarget::Table(NOTES),
        column(NOTES, "id"),
        column(AUTHORS, "missing"),
    ] {
        let given = [EntityAttributes::new(1, target)];

        assert!(
            said(Engine::Postgres, &[(created(), &given)]).is_err(),
            "{target:?}"
        );
    }
}

#[test]
fn a_snapshot_keeps_the_attributes_it_does_not_give_itself() {
    let own: &[_] =
        &[EntityAttributes::new(1, AttributeTarget::Table(AUTHORS))
            .attributes(&["#[derive(Ord)]"])];
    let mut folder = Folder::new(Engine::Postgres);

    folder
        .plan_with("2", &created(), own)
        .expect("the snapshot folds");
    folder.cover(
        Some(&created()),
        [("1", CoveredBody::Plan(&created(), CREATED))],
    );

    assert_eq!(
        lines(folder.take_declared_attributes()),
        [
            "table authors: ; #[derive(Ord)]",
            "table authors.name: ; #[serde(skip)]",
        ]
    );
}

#[test]
fn a_catalog_hands_the_attributes_on_and_leaves_them_out_of_its_checksums() {
    let step = || Fixture::new(metadata("1", MigrationKind::Incremental), created);
    let plain = [step().planned()];
    let marked = [step().attributes(CREATED).planned()];

    for engine in Engine::ALL {
        let followed = Folder::followed(engine, &catalog(&marked));
        let checksums = [&plain, &marked].map(|migrations| {
            catalog(migrations)
                .entries()
                .next()
                .expect("one migration")
                .checksum_for(engine.dialect())
        });

        assert_eq!(
            lines(followed.attributes),
            [
                "table authors: Who writes.; #[derive(Eq)]",
                "table authors.name: ; #[serde(skip)]",
            ]
        );
        assert_eq!(checksums[0], checksums[1]);
    }
}
