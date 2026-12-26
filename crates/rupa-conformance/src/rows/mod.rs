//! The streamed-result cases (`rows_*`), written once and emitted for both
//! modes by `rows_cases!`: `sync` runs them on a [`SyncHarness`], since
//! `Blocking` does not stream, and `asynchronous` on a [`Harness`]. The
//! ones that need no transaction run on pools too
//! ([`run_pool_rows`](crate::run_pool_rows)), and most run on one shared
//! connection ([`run_single_rows`](crate::run_single_rows)), with the
//! [`single`] case. [`opened`] holds the cases for repository streams
//! opened before they are read: by awaiting them, or, in a sync
//! repository, by calling them; [`loaded`] the cases for a model with
//! `#[loaded]` fields, whose stream loads each batch before yielding it;
//! [`beside`] the case for a cursor with a statement run beside its rows.
//!
//! [`SyncHarness`]: crate::SyncHarness
//! [`Harness`]: crate::Harness

use std::fmt::Debug;
use std::num::NonZeroUsize;

use rupa::Batch;
use rupa::fetch::Stream;
use rupa::prelude::*;

use crate::fixture::Note;

pub mod beside;
mod cases;
pub(crate) mod iterate;
pub mod loaded;
pub mod opened;
pub(crate) mod poll;
pub mod run_time_text;
mod shared;
pub mod single;

pub use cases::{asynchronous, sync};
pub(crate) use shared::{TWO, ok};
use shared::{assert_busy, every_note, note, notes_by, notes_in_twos, numbered, titles};
