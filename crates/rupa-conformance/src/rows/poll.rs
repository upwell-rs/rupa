//! Reading a stream without `StreamExt`.

use std::future::poll_fn;
use std::pin::Pin;

use rupa::fetch::Stream;

pub async fn next<S: Stream + Unpin>(items: &mut S) -> Option<S::Item> {
    poll_fn(|cx| Pin::new(&mut *items).poll_next(cx)).await
}

pub async fn collect<S: Stream + Unpin>(mut items: S) -> Vec<S::Item> {
    let mut out = Vec::new();

    while let Some(item) = next(&mut items).await {
        out.push(item);
    }

    out
}
