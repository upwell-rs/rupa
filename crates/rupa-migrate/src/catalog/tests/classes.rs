use rupa_core::schema::{
    BTree, BtreeGist, ClassSupport, ColumnType, Extension, Gin, Gist, Index, IndexColumn,
    IndexKind, IndexMethod, JsonbPathOps, OpClass, OperatorClass, TrgmOps,
};

use super::plans::{NOTES, assert_distinct_digests, notes_title, plan_digest};
use super::*;

const CLASS: OperatorClass = OperatorClass::new("custom_ops", Gin::METHOD)
    .extension(Extension::new("custom"))
    .postgres(ClassSupport::Named("custom_ops"))
    .mysql(ClassSupport::Unsupported("MySQL has no operator classes"))
    .sqlite(ClassSupport::Unsupported("SQLite has no operator classes"));

/// An index `name` of `kind` over `notes (title, body)`, each column with
/// its class.
fn classed_index(
    name: &'static str,
    kind: IndexMethod,
    title: Option<OperatorClass>,
    body: Option<OperatorClass>,
) -> Index {
    Index::new(
        name,
        NOTES,
        [
            IndexColumn {
                class: title,
                ..IndexColumn::new("title", ColumnType::Text)
            },
            IndexColumn {
                class: body,
                ..IndexColumn::new("body", ColumnType::Text)
            },
        ],
    )
    .method(kind)
}

/// A plan creating [`classed_index`] `notes_title`.
fn classed(kind: IndexMethod, title: Option<OperatorClass>, body: Option<OperatorClass>) -> Plan {
    Plan::new().create_index(classed_index("notes_title", kind, title, body))
}

#[test]
fn an_operator_classs_rendering_configuration_is_part_of_its_checksum() {
    let variants: [fn() -> Plan; 12] = [
        || classed(Gin::METHOD, None, None),
        || classed(Gin::METHOD, Some(CLASS), None),
        || classed(Gin::METHOD, None, Some(CLASS)),
        || classed(Gin::METHOD, Some(CLASS), Some(CLASS)),
        || {
            let class = OperatorClass {
                name: "other_ops",
                ..CLASS
            };

            classed(Gin::METHOD, Some(class), None)
        },
        || {
            classed(
                Gin::METHOD,
                Some(OperatorClass {
                    kind: "gist",
                    ..CLASS
                }),
                None,
            )
        },
        || {
            let class = OperatorClass {
                extension: None,
                ..CLASS
            };

            classed(Gin::METHOD, Some(class), None)
        },
        || {
            classed(
                Gin::METHOD,
                Some(CLASS.extension(Extension::new("other"))),
                None,
            )
        },
        || {
            classed(
                Gin::METHOD,
                Some(CLASS.postgres(ClassSupport::Default)),
                None,
            )
        },
        || {
            classed(
                Gin::METHOD,
                Some(CLASS.postgres(ClassSupport::Named("x_ops"))),
                None,
            )
        },
        || classed(Gin::METHOD, Some(CLASS.mysql(ClassSupport::Default)), None),
        || {
            classed(
                Gin::METHOD,
                Some(CLASS.sqlite(ClassSupport::Named("x_ops"))),
                None,
            )
        },
    ];

    assert_distinct_digests(&variants, "every class setting is part of the identity");
}

#[test]
fn rewording_why_a_dialect_lacks_a_class_keeps_the_checksum() {
    let reworded: [fn() -> Plan; 2] = [
        || {
            classed(
                Gin::METHOD,
                Some(CLASS.mysql(ClassSupport::Unsupported("a"))),
                None,
            )
        },
        || {
            classed(
                Gin::METHOD,
                Some(CLASS.mysql(ClassSupport::Unsupported("b"))),
                None,
            )
        },
    ];

    assert_eq!(plan_digest(reworded[0]), plan_digest(reworded[1]));
}

/// Classes are appended only when an index has one, so an unclassed index
/// keeps the checksum it had before classes existed: the pinned digests of
/// `schema_encoding_is_stable` and `index_method_and_column_kind_encoding_is_stable`
/// cover it.
#[test]
fn an_index_without_classes_encodes_as_before() {
    let explicit_none = plan_digest(|| classed(BTree::METHOD, None, None));
    let literal = plan_digest(|| {
        Plan::new().create_index(Index::new(
            "notes_title",
            NOTES,
            [
                IndexColumn::new("title", ColumnType::Text),
                IndexColumn::new("body", ColumnType::Text),
            ],
        ))
    });

    assert_eq!(explicit_none, literal);
}

#[test]
fn extensions_are_checksummed_by_name_and_direction() {
    let variants: [fn() -> Plan; 4] = [
        || Plan::new().create_extension(Extension::PG_TRGM),
        || Plan::new().create_extension(Extension::BTREE_GIST),
        || Plan::new().drop_extension(Extension::PG_TRGM),
        || Plan::new().create_index(notes_title()),
    ];

    assert_distinct_digests(&variants, "extension steps are part of the identity");
}

/// Pins the encodings of extensions and of the built-in operator classes.
/// Changing this value changes applied checksums: it needs a new
/// `CHECKSUM_FORMAT`, never an updated expectation.
#[test]
fn extension_and_operator_class_encoding_is_stable() {
    let checksum = plan_digest(|| {
        Plan::new()
            .create_extension(Extension::PG_TRGM)
            .create_extension(Extension::BTREE_GIST)
            .create_index(classed_index(
                "notes_trgm",
                Gin::METHOD,
                Some(<TrgmOps as OpClass<Gin>>::CLASS),
                None,
            ))
            .create_index(classed_index(
                "notes_gist",
                Gist::METHOD,
                Some(BtreeGist::CLASS),
                Some(<TrgmOps as OpClass<Gist>>::CLASS),
            ))
            .create_index(classed_index(
                "notes_path",
                Gin::METHOD,
                None,
                Some(JsonbPathOps::CLASS),
            ))
            .drop_extension(Extension::PG_TRGM)
    });

    assert_eq!(
        checksum.to_string(),
        "a6c148a92a560ec75e9f15bdfa80fedb1432130ac1fab02d0b790a6e14089524"
    );
}
