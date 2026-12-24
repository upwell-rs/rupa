//! Generating from a database a container test started.

use std::path::{Path, PathBuf};
use std::process::Command;

/// What `generate` wrote for the server at `url`: the source of its
/// generated entities, which must also parse as Rust.
pub fn generate(engine: &str, url: &str) -> String {
    let out: PathBuf =
        std::env::temp_dir().join(format!("rupa-schema-tests-{}-{engine}", std::process::id()));
    let source = run_generator(engine, url, &out);

    std::fs::remove_dir_all(&out).expect("remove the generated directory");
    syn::parse_file(&source).expect("the generated source parses");

    source
}

/// Runs `generate` for the server at `url` with `OUT_DIR` set to `out`, and
/// reads what it wrote, failing with its output if it failed.
fn run_generator(engine: &str, url: &str, out: &Path) -> String {
    let output = Command::new(env!("CARGO_BIN_EXE_generate"))
        .args([engine, url])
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
                    .value(row)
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
