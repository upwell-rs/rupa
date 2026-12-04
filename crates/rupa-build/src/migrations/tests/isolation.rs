use super::{Error, Violation};
use crate::migrations::isolation::{Layout, check};

fn helper(relative: &[&str]) -> Vec<String> {
    relative.iter().map(ToString::to_string).collect()
}

fn violation(source: &str, layout: Layout<'_>) -> Option<Violation> {
    match check("migration.rs", source, layout) {
        Ok(()) => None,
        Err(Error::Isolation { violation, .. }) => Some(violation),
        Err(error) => panic!("unexpected error: {error}"),
    }
}

#[test]
fn self_contained_migrations_and_external_crates_are_allowed() {
    let root = helper(&["mod.rs"]);
    let nested = helper(&["slug.rs"]);
    let deeper = helper(&["text", "slug.rs"]);
    let cases = [
        (
            "use rupa::{raw, select};\n#[derive(rupa::Entity)]\nstruct Note { id: i64 }\npub(crate) struct M;\nmod inner { use super::Note; }",
            Layout::File,
        ),
        (
            "mod slug;\nconst WORDS: &str = include_str!(\"data/words.txt\");",
            Layout::Directory {
                depth: 0,
                relative: &root,
            },
        ),
        (
            "use super::Note;",
            Layout::Directory {
                depth: 1,
                relative: &nested,
            },
        ),
        (
            "const W: &str = include_str!(\"../data.txt\");",
            Layout::Directory {
                depth: 2,
                relative: &deeper,
            },
        ),
        (
            "fn f() { let v = vec![self::g()]; }\nfn g() {}",
            Layout::File,
        ),
        (
            "const D: &[u8] = include_bytes!(\"data/seed.bin\");",
            Layout::Directory {
                depth: 1,
                relative: &nested,
            },
        ),
    ];

    for (source, layout) in cases {
        assert_eq!(violation(source, layout), None, "{source}");
    }
}

const TYPED_TABLES: &str = r#"
rupa::table!(Authors = "authors" {
    #[id]
    id: i64,
});

rupa::table!(
    /// The accounts table as this migration sees it.
    Accounts = "main"."accounts" {
        #[id(generated)]
        id: i64,
        #[column(references = Authors)]
        author_id: Option<i64>,
        nick: Option<rupa::VarChar<64>>,
    }
);

fn up() -> rupa::migrate::Plan {
    rupa::migrate::Plan::new().create_table(rupa::migrate::schema::Table::of::<Accounts>())
}
"#;

#[test]
fn typed_table_declarations_are_self_contained() {
    assert_eq!(violation(TYPED_TABLES, Layout::File), None);
}

#[test]
fn a_typed_table_reaching_application_code_is_rejected() {
    let source = "rupa::table!(Accounts = \"accounts\" {\n    #[id]\n    id: i64,\n    #[column(references = crate::db::Authors)]\n    author_id: i64,\n});";

    assert_eq!(
        violation(source, Layout::File),
        Some(Violation::CratePath("crate::db::Authors".into()))
    );
}

#[test]
fn reaching_application_code_or_foreign_files_is_rejected() {
    let nested = helper(&["slug.rs"]);
    let cases = [
        (
            "use crate::Note;",
            Layout::File,
            Violation::CratePath("crate::Note".into()),
        ),
        (
            "use crate::{Note, Repo};",
            Layout::File,
            Violation::CratePath("crate::Note".into()),
        ),
        (
            "fn f() { crate::db::Note::default(); }",
            Layout::File,
            Violation::CratePath("crate::db::Note::default".into()),
        ),
        (
            "use super::Note;",
            Layout::File,
            Violation::SuperPath("super::Note".into()),
        ),
        (
            "use super::super::Note;",
            Layout::Directory {
                depth: 1,
                relative: &nested,
            },
            Violation::SuperPath("super::super::Note".into()),
        ),
        (
            "fn f() { let n = vec![crate::Note]; }",
            Layout::File,
            Violation::CratePath("crate::Note".into()),
        ),
        (
            "#[derive(crate::Entity)]\nstruct Note;",
            Layout::File,
            Violation::CratePath("crate::Entity".into()),
        ),
        (
            "#[app::audited(crate::db::Note)]\nfn up() {}",
            Layout::File,
            Violation::CratePath("crate::db::Note".into()),
        ),
        (
            "const S: &str = include_str!(\".words.txt\");",
            Layout::Directory {
                depth: 1,
                relative: &nested,
            },
            Violation::Include(".words.txt".into()),
        ),
        (
            "const D: &[u8] = include_bytes!(\".data/seed.bin\");",
            Layout::Directory {
                depth: 1,
                relative: &nested,
            },
            Violation::Include(".data/seed.bin".into()),
        ),
        (
            "macro_rules! m { () => { $crate::Note } }",
            Layout::File,
            Violation::CratePath("crate::Note".into()),
        ),
        (
            "#[path = \"../shared.rs\"]\nmod shared {}",
            Layout::File,
            Violation::PathAttribute,
        ),
        (
            "mod helpers;",
            Layout::File,
            Violation::OutOfLineModule("helpers".into()),
        ),
        (
            "const S: &str = include_str!(\"0001_x.sql\");",
            Layout::File,
            Violation::Include("0001_x.sql".into()),
        ),
        (
            "const S: &str = include_str!(\"../../outside.txt\");",
            Layout::Directory {
                depth: 1,
                relative: &nested,
            },
            Violation::Include("../../outside.txt".into()),
        ),
    ];

    for (source, layout, expected) in cases {
        assert_eq!(violation(source, layout), Some(expected), "{source}");
    }
}

#[test]
fn includes_nested_in_macros_and_attributes_are_checked() {
    let nested = helper(&["slug.rs"]);
    let directory = Layout::Directory {
        depth: 1,
        relative: &nested,
    };
    let outside = || Violation::Include("../seed.sql".into());
    let cases = [
        (
            "fn up() -> String { format!(\"{}\", include_str!(\"../seed.sql\")) }",
            Layout::File,
            outside(),
        ),
        (
            "fn up() -> String { format!(\"{}\", std::include_str!(\"../seed.sql\")) }",
            directory,
            outside(),
        ),
        (
            "fn up() { let v = vec![concat!(\"a\", include_str!(\"../seed.sql\"))]; }",
            Layout::File,
            outside(),
        ),
        (
            "const B: &[u8] = &[0; include_bytes!(\"../seed.sql\").len()];",
            Layout::File,
            outside(),
        ),
        (
            "fn up() { println!(\"{}\", include!(\"../seed.sql\")); }",
            Layout::File,
            outside(),
        ),
        (
            "#[doc = include_str!(\"../seed.sql\")]\nfn up() {}",
            Layout::File,
            outside(),
        ),
        (
            "#![doc = include_str!(\"../seed.sql\")]\nfn up() {}",
            Layout::File,
            outside(),
        ),
        (
            "#[cfg_attr(all(), doc = include_str!(\"../seed.sql\"))]\nfn up() {}",
            Layout::File,
            outside(),
        ),
        (
            "#[app::audited(include_str!(\"../seed.sql\"))]\nfn up() {}",
            Layout::File,
            outside(),
        ),
        (
            "macro_rules! seed { () => { include_str!(\"../seed.sql\") } }",
            Layout::File,
            outside(),
        ),
        (
            "macro_rules! seed { ($p:literal) => { include_str!($p) } }",
            Layout::File,
            Violation::Include("$ p".into()),
        ),
        (
            "use std::include_str as seed;\nconst S: &str = seed!(\"../seed.sql\");",
            Layout::File,
            Violation::IncludeRename("std::include_str".into()),
        ),
        (
            "#[cfg_attr(all(), path = \"../shared.rs\")]\nmod shared {}",
            directory,
            Violation::PathAttribute,
        ),
        (
            "#[cfg_attr(unix, cfg_attr(all(), path = \"../shared.rs\"))]\nmod shared;",
            directory,
            Violation::PathAttribute,
        ),
        (
            "mod inner { #[path = \"../../shared.rs\"] mod shared; }",
            directory,
            Violation::PathAttribute,
        ),
    ];

    for (source, layout, expected) in cases {
        assert_eq!(violation(source, layout), Some(expected), "{source}");
    }

    let root = helper(&["mod.rs"]);
    let inside = Layout::Directory {
        depth: 0,
        relative: &root,
    };

    assert_eq!(
        violation(
            "fn up() -> String { format!(\"{}\", include_str!(\"data/seed.sql\")) }",
            inside,
        ),
        None,
        "a nested include of a hashed file stays allowed"
    );
}

#[test]
fn unparsable_sources_report_their_logical_path() {
    let error = check("2_broken.rs", "fn {", Layout::File).expect_err("parse failure");

    assert!(
        matches!(error, Error::Parse { ref path, .. } if path == "2_broken.rs"),
        "{error}"
    );
    assert!(
        std::error::Error::source(&error).is_some_and(|source| source.is::<syn::Error>()),
        "the parser's own error is the source"
    );
}
