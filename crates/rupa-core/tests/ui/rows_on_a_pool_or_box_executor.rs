#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::asynchronous::{self, SingleConnection, TxConnection};
use rupa_core::prelude::*;
use rupa_core::sync::{self, BoxExecutor};

fn from_a_box_executor(executor: &BoxExecutor) {
    let _ = sync::Portal::rows(executor, select::<User>().streamed());
}

fn from_a_pool<E: TxConnection + Sync + 'static>(pool: &SingleConnection<E>) {
    let _ = asynchronous::Portal::rows(pool, select::<User>().streamed());
}

fn main() {}
