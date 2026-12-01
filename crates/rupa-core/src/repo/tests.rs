use std::future::Future;
use std::pin::pin;
use std::task::{Context, Poll, Waker};

use super::*;

fn assert_send<T: Send>(_: &T) {}

#[test]
fn repo_future_polls_the_wrapped_future() {
    let text = String::from("borrowed");
    let future = RepoFuture::new(async { text.len() });
    let mut cx = Context::from_waker(Waker::noop());

    assert_send(&future);

    let future = pin!(future);

    assert_eq!(future.poll(&mut cx), Poll::Ready(8));
}

#[test]
fn repo_future_debug_hides_its_storage() {
    let future = RepoFuture::new(async { 1 });

    assert_eq!(format!("{future:?}"), "RepoFuture { .. }");
}
