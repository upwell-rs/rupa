//! Pins the allocations per call of the `allocs` bench cases that need no
//! server, so a change that adds (or removes) an allocation on a hot path
//! fails here and is seen in review.
//!
//! The pins are exact: the counts are deterministic (same cases, same
//! order, counted on the measuring thread only), so any difference is a
//! real change. A drop is a win to record, not noise to tolerate; pinning
//! only an upper bound would let the documented numbers go stale. Every
//! case must also allocate the same amount on every call, so nothing
//! amortized (a buffer growing now and then) hides in a per-call figure.

use rupa::prelude::*;
use rupa_bench::allocs::{
    self, AuthorModel, Case, CommentModel, CountingAlloc, MEMBERS_SQLITE_DDL, MemberModel,
    MemberRow, NOTES_SQLITE_DDL, NewNote, NoteModel, POSTS_SQLITE_DDL, Post, PostModel, members,
};
use rupa_driver_rusqlite::SqliteExecutor;

#[global_allocator]
static ALLOC: CountingAlloc = CountingAlloc;

/// Unmeasured calls first: they fill the render and statement caches.
const WARMUP: usize = 100;
/// Measured calls per case: enough to show that each call allocates alike.
const CALLS: usize = 1_000;

/// Allocations per warm call, per case. Keep in step with the table in
/// `docs/benchmarks.md` ("Allocations per call").
const PINS: &[(&str, u64)] = &[
    ("build/get_by_id", 4),
    ("build/get_by_str_id", 5),
    ("build/get_by_string_id", 6),
    ("build/get_by_composite_id", 9),
    ("build/email_and_nick", 9),
    ("render/uncached/get_by_id", 5),
    ("render/uncached/email_and_nick", 8),
    ("render/cached/get_by_id", 1),
    ("render/cached/email_and_nick", 3),
    ("decode/member", 2),
    ("pool/checkout_return", 0),
    ("pool/database_checkout_return", 2),
    ("pool/database_begin_rollback", 6),
    ("sqlite/executor_by_id", 13),
    ("sqlite/executor_by_composite_id", 17),
    ("sqlite/blocking_executor_by_id", 13),
    ("sqlite/repo_by_id", 8),
    ("sqlite/repo_by_str_id", 6),
    ("sqlite/repo_email_and_nick", 8),
    ("sqlite/repo_insert", 1),
    ("sqlite/repo_update", 1),
    ("sqlite/repo_patch", 1),
    ("sqlite/dyn_repo_by_id", 9),
    ("sqlite/dyn_repo_database_by_id", 10),
    ("sqlite/dyn_repo_database_email_and_nick", 10),
    ("memory/async_executor_by_id", 15),
    ("memory/static_repo_by_id", 14),
    ("memory/dyn_repo_by_id", 15),
    ("memory/dyn_repo_by_id/100_rows", 114),
];

/// Allocations per warm call of the writes through the builders: each flat
/// model beside the derived shape of the same row, then the nested writes.
const WRITE_PINS: &[(&str, u64)] = &[
    ("sqlite/insert_insertable", 7),
    ("sqlite/insert_model", 7),
    ("sqlite/update_updatable", 10),
    ("sqlite/update_model", 10),
    ("sqlite/nested_insert", 59),
    ("sqlite/nested_update", 87),
];

/// An in-memory SQLite database with the tables of `ddl`.
fn database(ddl: &str) -> SqliteExecutor {
    let mut exec = SqliteExecutor::open_in_memory().expect("SQLite opens");

    exec.connection()
        .execute_batch(ddl)
        .expect("tables created");

    exec
}

/// The seeded members' table, holding the one row the flat updates write.
fn member_database() -> SqliteExecutor {
    let exec = database(MEMBERS_SQLITE_DDL);

    insert::<allocs::Member>()
        .values(&members())
        .affected()
        .execute(&exec)
        .expect("members seeded");

    exec
}

/// A post of an author with two comments, new when `ids` is false, else as
/// the first insert stores it.
fn post(ids: bool) -> PostModel {
    let id = |id| ids.then_some(id);
    let comment = |key, body: &str| CommentModel {
        id: id(key),
        body: body.to_owned(),
    };

    PostModel {
        id: id(1),
        title: "a title".to_owned(),
        author: AuthorModel {
            id: id(1),
            name: "Ada".to_owned(),
        },
        comments: vec![comment(1, "first"), comment(2, "second")],
    }
}

/// The cases of [`WRITE_PINS`], in its order.
fn writes() -> Vec<Case> {
    let (inserts, model_inserts) = (database(NOTES_SQLITE_DDL), database(NOTES_SQLITE_DDL));
    let (updates, model_updates) = (member_database(), member_database());
    let (graphs, saved) = (database(POSTS_SQLITE_DDL), database(POSTS_SQLITE_DDL));
    let (email, nick) = allocs::member_fields(42);
    let new_note = NewNote {
        member: 42,
        body: "a note of some length".to_owned(),
    };
    let note_model = NoteModel {
        member: new_note.member,
        body: new_note.body.clone(),
    };
    let member_model = MemberModel {
        id: 42,
        email,
        nick,
    };
    let row = MemberRow {
        id: member_model.id,
        email: Some(member_model.email.clone()),
        nick: Some(member_model.nick.clone()),
    };
    let (new_post, stored_post) = (post(false), post(true));

    insert::<Post>()
        .value(&new_post)
        .execute(&saved)
        .expect("inserts");

    vec![
        Case::new("sqlite/insert_insertable", None, move || {
            let rows = insert::<allocs::Note>()
                .value(&new_note)
                .affected()
                .execute(&inserts);

            assert_eq!(rows.expect("inserts"), 1);
        }),
        Case::new("sqlite/insert_model", None, move || {
            let rows = insert::<allocs::Note>()
                .value(&note_model)
                .affected()
                .execute(&model_inserts);

            assert_eq!(rows.expect("inserts"), 1);
        }),
        Case::new("sqlite/update_updatable", None, move || {
            let rows = update::<allocs::Member>()
                .one(&row)
                .affected()
                .execute(&updates);

            assert_eq!(rows.expect("updates"), 1);
        }),
        Case::new("sqlite/update_model", None, move || {
            let rows = update::<allocs::Member>()
                .one(&member_model)
                .affected()
                .execute(&model_updates);

            assert_eq!(rows.expect("updates"), 1);
        }),
        Case::new("sqlite/nested_insert", None, move || {
            let id = insert::<Post>().value(&new_post).execute(&graphs);

            assert!(id.expect("inserts") > 0);
        }),
        Case::new("sqlite/nested_update", None, move || {
            update::<Post>()
                .one(&stored_post)
                .execute(&saved)
                .expect("updates");
        }),
    ]
}

#[test]
fn counting_allocator_is_installed() {
    assert!(
        allocs::installed(),
        "CountingAlloc is not the global allocator"
    );
}

/// Fails, naming every difference, unless each case allocates on every call
/// what its pin says.
fn assert_pins(mut cases: Vec<Case>, pins: &[(&str, u64)]) {
    let mut mismatches = Vec::new();

    assert!(
        allocs::installed(),
        "CountingAlloc is not the global allocator"
    );
    assert_eq!(
        cases.iter().map(|case| case.name).collect::<Vec<_>>(),
        pins.iter().map(|(name, _)| *name).collect::<Vec<_>>(),
        "every case needs a pin, in the same order",
    );

    for (case, (_, pinned)) in cases.iter_mut().zip(pins) {
        let measured = case.measure(WARMUP, CALLS);

        match measured.allocations_per_call() {
            Some(per_call) if per_call == *pinned => {}
            Some(per_call) => mismatches.push(format!(
                "  {}: pinned {pinned}, measured {per_call}",
                case.name
            )),
            None => mismatches.push(format!(
                "  {}: pinned {pinned}, measured {:.2} on average (not the same on every call)",
                case.name,
                measured.mean_allocations()
            )),
        }
    }

    assert!(
        mismatches.is_empty(),
        "allocations per call changed:\n{}\n\n\
         If the change is intended, update the pins in crates/rupa-bench/tests/allocs.rs and, \
         for PINS, the \"Allocations per call\" table in docs/benchmarks.md; \
         `cargo bench -p rupa-bench --bench allocs` prints the new table.",
        mismatches.join("\n"),
    );
}

#[test]
fn allocations_per_call_match_the_pins() {
    assert_pins(allocs::local(), PINS);
}

#[test]
fn writes_allocate_as_pinned() {
    assert_pins(writes(), WRITE_PINS);
}

#[test]
fn a_flat_model_allocates_no_more_than_the_derived_shape() {
    let measured: Vec<u64> = writes()
        .iter_mut()
        .take(4)
        .map(|case| case.measure(WARMUP, CALLS).counts.allocations)
        .collect();
    let [insertable, insert_model, updatable, update_model] = measured[..] else {
        panic!("expected the four flat writes, got {measured:?}");
    };

    assert!(
        insert_model <= insertable,
        "insert: model {insert_model}, Insertable {insertable}, over {CALLS} calls"
    );
    assert!(
        update_model <= updatable,
        "update: model {update_model}, Updatable {updatable}, over {CALLS} calls"
    );
}
