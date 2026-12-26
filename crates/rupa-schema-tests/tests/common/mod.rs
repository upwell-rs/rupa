//! Generating from a database a container test started, and writing rows
//! through generated types.

#![allow(
    dead_code,
    unused_macros,
    unused_imports,
    reason = "each test binary uses a part"
)]

use std::path::{Path, PathBuf};
use std::process::Command;

use rupa::DialectId;
use rupa::migrate::sync::{Migration, Session};
use rupa::migrate::{Catalog, Planned, VersionScheme};
use rupa_schema_tests_migrations::{Set, Under, under};

/// The url of the database of `set` on the server of `url`, which names
/// another of its databases.
pub fn set_url(url: &str, set: Set) -> String {
    let (server, _) = url.rsplit_once('/').expect("a database in the url");

    format!("{server}/{}", set.name())
}

/// Applies the migrations of `set`, as `dialect` runs them, to `db`, the
/// empty database at `url`, then checks that `generate` of it gives `files`.
pub fn migrate_set<D>(
    db: &mut D,
    dialect: DialectId,
    engine: &str,
    url: &str,
    set: Set,
    files: &str,
) where
    D: Session,
    D::Error: std::fmt::Debug,
    Planned<Under>: Migration<D>,
{
    let entries = under(dialect, set);
    let catalog =
        Catalog::new(set.name(), VersionScheme::Numbered, &entries).expect("valid catalog");

    db.apply(&catalog).expect("migrations apply");

    assert_eq!(
        below_header(&generate(engine, url, Some(set.name()))),
        files,
        "{}",
        set.name()
    );
}

/// What `generate` wrote for the server at `url`, which the migrations of
/// `set` ran on if given: the source of its generated entities, which must
/// also parse as Rust.
pub fn generate(engine: &str, url: &str, set: Option<&str>) -> String {
    let out: PathBuf = std::env::temp_dir().join(format!(
        "rupa-schema-tests-{}-{engine}-{}",
        std::process::id(),
        set.unwrap_or("all")
    ));
    let source = run_generator(engine, url, set, &out);

    std::fs::remove_dir_all(&out).expect("remove the generated directory");
    syn::parse_file(&source).expect("the generated source parses");

    source
}

/// Runs `generate` for the server at `url` with `OUT_DIR` set to `out`, and
/// reads what it wrote, failing with its output if it failed.
fn run_generator(engine: &str, url: &str, set: Option<&str>, out: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_generate"))
        .args([engine, url])
        .args(set)
        .env("OUT_DIR", out)
        .output()
        .expect("run the generator");

    assert!(
        output.status.success(),
        "the generator failed: {}",
        String::from_utf8_lossy(&output.stderr)
    );

    std::fs::read_to_string(out.join("rupa-schema/generated.rs"))
        .expect("the generator wrote its source")
}

/// Compares `source` with `tests/generated/<engine>.rs`, which the test
/// also compiles. With `RUPA_BLESS` set, writes `source` there instead.
pub fn assert_pinned(engine: &str, source: &str) {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/generated")
        .join(format!("{engine}.rs"));
    let pinned = std::fs::read_to_string(&path).unwrap_or_default();

    if std::env::var_os("RUPA_BLESS").is_some() {
        std::fs::write(&path, source).expect("write the pinned source");

        return;
    }

    assert!(
        pinned == source,
        "{} differs from the generated source; rerun with RUPA_BLESS=1 to update it, \
         then review the diff.\n--- generated ---\n{source}",
        path.display()
    );
}

/// Defines `round_trip` for the executor `$executor`: it inserts each row,
/// then reads it back by its id and checks that it is equal.
macro_rules! round_trip_on {
    ($executor:ty) => {
        /// Inserts each of `rows`, then checks that reading it by its id
        /// gives it back.
        fn round_trip<E>(db: &$executor, rows: &[E])
        where
            E: rupa::Entity
                + rupa::CanInsert
                + rupa::CanGet
                + rupa::Insertable<E>
                + PartialEq
                + std::fmt::Debug,
        {
            use rupa::Execute as _;

            for row in rows {
                rupa::insert::<E>()
                    .values(row)
                    .affected()
                    .execute(db)
                    .expect("insert");

                assert_eq!(
                    rupa::get::<E>(&row.id()).execute(db).expect("get").as_ref(),
                    Some(row)
                );
            }
        }
    };
}

pub(crate) use round_trip_on;

/// The source the build script wrote for `stream`, without its header,
/// which names the stream.
macro_rules! generated {
    ($stream:expr) => {
        common::below_header(include_str!(concat!(
            env!("OUT_DIR"),
            "/rupa-schema/",
            $stream,
            ".rs"
        )))
    };
}

pub(crate) use generated;

/// `source` without its first line.
pub fn below_header(source: &str) -> &str {
    source.split_once('\n').expect("a header line").1
}

/// Writes rows through the types generated of the `steps` set in the module
/// `$schema`, with the `round_trip` of [`round_trip_on!`], and reads them
/// back. An insert leaves out `customers.visits`, which has a default, so
/// the rows hold that.
macro_rules! round_trip_steps {
    ($db:expr, $schema:ident) => {{
        use $schema::{Customers, Level, Lines, Purchases, Shipments, State};

        let customer = |id, email: Option<&str>| Customers {
            id,
            full_name: rupa::VarChar::new(format!("Ada {id}")).expect("short"),
            tier: Level::Trial,
            seen: Level::Free | Level::Plus,
            email: email.map(|email| rupa::VarChar::new(email).expect("short")),
            visits: 0,
        };
        let purchase = |id, note: Option<&str>| Purchases {
            id,
            customer_id: 1,
            total: 12.5,
            open: true,
            receipt: note.map(|note| note.as_bytes().to_vec().into()),
            note: note.map(str::to_owned),
        };

        round_trip(
            $db,
            &[customer(1, None), customer(2, Some("ada@example.com"))],
        );
        round_trip($db, &[purchase(1, None), purchase(2, Some("paid"))]);
        round_trip(
            $db,
            &[Lines {
                id: 1,
                order_id: 1,
                quantity: 2,
            }],
        );
        round_trip(
            $db,
            &[Shipments {
                id: 1,
                purchase_id: 2,
                state: State::Closed,
            }],
        );
    }};
}

pub(crate) use round_trip_steps;

/// Writes rows through the types generated of the `unique` set in the module
/// `$schema`, as [`round_trip_steps!`] does.
macro_rules! round_trip_codes {
    ($db:expr, $schema:ident) => {{
        let code = |id, scope| $schema::Codes {
            id,
            code: rupa::VarChar::new("A-1").expect("short"),
            scope,
        };

        round_trip($db, &[code(1, 1), code(2, 2)]);
    }};
}

pub(crate) use round_trip_codes;
