//! Heap allocations per call, for the `allocs` bench and the test that pins
//! its counts (`tests/allocs.rs`).
//!
//! Both binaries install [`CountingAlloc`] as their global allocator; the
//! timing benches don't, so counting never distorts their numbers. See
//! `docs/benchmarks.md` for the method and results.

mod cases;
mod counter;
mod model;
mod postgres;
mod seed;

pub use cases::{Case, Lookups, ids, local, memory, ready, sans_io, sqlite};
pub use counter::{CountingAlloc, Counts, Measured, count, installed, measure};
pub use model::{
    AsyncMembers, AsyncMembersRepo, Author, AuthorModel, Comment, CommentModel, HANDLES_SQLITE_DDL,
    Handle, Handles, HandlesRepo, MEMBERS, MEMBERS_POSTGRES_DDL, MEMBERS_SQLITE_DDL, Member,
    MemberModel, MemberRow, Members, MembersRepo, NOTES_SQLITE_DDL, NewNote, Note, NoteModel,
    POSTS_SQLITE_DDL, Post, PostModel, SEATS_SQLITE_DDL, Seat, StaticMembers, StaticMembersRepo,
    handle_name, handles, member_fields, members, seats,
};
pub use postgres::{POSTGRES_CASES, postgres};
pub use seed::{database, seed_members, seeded_pool};
