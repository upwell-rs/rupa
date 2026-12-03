#[path = "../fixtures/mod.rs"]
mod fixtures;
use fixtures::User;
use rupa_core::asynchronous::{SingleConnection, TxConnection};
use rupa_core::prelude::*;
use rupa_core::sync::BoxExecutor;

fn from_a_box_executor(executor: &BoxExecutor) {
    let _ = select::<User>().streamed().execute(executor);
}

fn from_a_pool<E: TxConnection + Sync + 'static>(pool: &SingleConnection<E>) {
    let _ = select::<User>().streamed().execute(pool);
}

fn main() {}
