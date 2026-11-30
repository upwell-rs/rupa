use rupa_core::schema::{
    BTree, ClassSupport, ColumnType, Gin, Index, IndexColumn, IndexKind, IndexMethod, OperatorClass,
};

use super::plans::{NOTES, assert_distinct_digests, plan_digest};
use super::*;

const CLASS: OperatorClass = OperatorClass::new("custom_ops", Gin::METHOD)
    .extension("custom")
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
        || classed(Gin::METHOD, Some(CLASS.extension("other")), None),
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

/// Pins the encodings of PostgreSQL's extension steps (native operations)
/// and of its operator classes. Changing this value changes applied
/// checksums: it needs a new `CHECKSUM_FORMAT`, never an updated
/// expectation.
#[cfg(feature = "postgres")]
#[test]
fn extension_and_operator_class_encoding_is_stable() {
    use rupa_core::schema::{Gist, OpClass};

    use crate::postgres::{BtreeGist, Extension, JsonbPathOps, PgPlanExt, TrgmOps};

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
        "6c69aa223c9e8d62d6afc64b0a4c45745eee9b2f529c91397e98f17fafd16574"
    );
}
