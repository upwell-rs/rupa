//! Helpers the row cases share: the notes they read, in the order and the
//! batches they read them in.

use std::fmt::Debug;
use std::num::NonZeroUsize;

use rupa::Batch;
use rupa::fetch::Stream;
use rupa::prelude::*;

use crate::fixture::{NewNote, Note};

pub(crate) const TWO: NonZeroUsize = NonZeroUsize::new(2).expect("two is not zero");

pub(super) fn note(title: String) -> NewNote {
    NewNote {
        title,
        pinned: false,
    }
}

pub(super) fn titles(notes: impl IntoIterator<Item = Note>) -> Vec<String> {
    notes.into_iter().map(|n| n.title).collect()
}

pub(super) fn numbered(count: usize) -> Vec<String> {
    (1..=count).map(|n| format!("n{n}")).collect()
}

/// Every note, oldest first, one at a time.
pub(super) fn every_note() -> Query<impl Iterator<Item = Note> + Stream<Item = Note>> {
    select::<Note>().order_by(Note::ID.asc()).streamed()
}

/// Every note, oldest first, in batches of `N`.
pub(super) fn notes_by<const N: usize>()
-> Query<impl Iterator<Item = Batch<N, Note>> + Stream<Item = Batch<N, Note>>> {
    select::<Note>().order_by(Note::ID.asc()).batched()
}

/// Every note, oldest first, in batches of two.
pub(super) fn notes_in_twos() -> Query<impl Iterator<Item = Vec<Note>> + Stream<Item = Vec<Note>>> {
    select::<Note>().order_by(Note::ID.asc()).batches(TWO)
}

pub(crate) fn ok<T, E: Debug>(items: Vec<Result<T, E>>) -> Vec<T> {
    items
        .into_iter()
        .collect::<Result<_, _>>()
        .expect("every item reads")
}

pub(super) fn assert_busy<T: Debug, E: Debug>(result: Result<T, E>, what: &str) {
    match result {
        Ok(value) => panic!("{what}: expected TxError::Busy, got Ok({value:?})"),
        Err(error) => {
            let error = format!("{error:?}");

            assert!(error.contains("Busy"), "{what}: {error}");
        }
    }
}
