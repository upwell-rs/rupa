//! The startup gate runs before construction: a component that queries the
//! schema while it is being built sees the applied migrations, and a failed
//! check stops startup before it is built. A separate test binary, so its
//! counters are its own.

mod support;

use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};

use rupa_example_upwell::{Example, NoteRepository};
use support::{Scratch, pending, source};
use upwell::component;

/// How often [`Probe`]'s factory ran.
static BUILDS: AtomicUsize = AtomicUsize::new(0);

/// How often [`Probe`]'s factory found the `notes` table while it ran.
static SAW_SCHEMA: AtomicUsize = AtomicUsize::new(0);

/// A component that reads the schema while it is built.
#[component(factory = build_probe)]
pub struct Probe;

async fn build_probe(repository: Arc<dyn NoteRepository>) -> Probe {
    BUILDS.fetch_add(1, Ordering::SeqCst);

    if repository.all().is_ok() {
        SAW_SCHEMA.fetch_add(1, Ordering::SeqCst);
    }

    Probe
}

/// One test, since both runs share the counters.
#[tokio::test]
async fn schema_dependent_components_are_built_only_after_the_gate() {
    let scratch = Scratch::new("preconstruction");

    let refused = Example::builder()
        .expect("the generated builder constructs")
        .config_source(source(&scratch.toml("check")))
        .prepare()
        .expect("the application prepares")
        .build()
        .await;

    assert!(refused.is_err(), "a pending schema stops startup");
    assert_eq!(
        BUILDS.load(Ordering::SeqCst),
        0,
        "nothing needing the database was built"
    );
    assert_eq!(
        pending(&scratch.database("primary.db")),
        4,
        "check ran no migration"
    );

    let _app = Example::builder()
        .expect("the generated builder constructs")
        .config_source(source(&scratch.toml("apply")))
        .prepare()
        .expect("the application prepares")
        .build()
        .await
        .expect("the application builds after applying migrations");

    assert_eq!(BUILDS.load(Ordering::SeqCst), 1);
    assert_eq!(
        SAW_SCHEMA.load(Ordering::SeqCst),
        1,
        "the factory ran after the migrations created its tables"
    );
    assert_eq!(pending(&scratch.database("primary.db")), 0);
}
