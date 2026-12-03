#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::asynchronous;
use rupa_core::fetch::Stream;
use rupa_core::prelude::*;
use rupa_core::sync;

fn lazily() -> Query<impl Iterator<Item = User>> {
    select::<User>().streamed()
}

fn polled() -> Query<impl Stream<Item = User>> {
    select::<User>().streamed()
}

fn iterator_on_async<P: asynchronous::Portal>(tx: &P) {
    let _ = lazily().execute(tx);
}

fn stream_on_sync<P: sync::Portal>(tx: &P) {
    let _ = polled().execute(tx);
}

fn main() {}
