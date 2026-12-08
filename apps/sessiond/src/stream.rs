//! The next item of a stream, without a stream-extension crate.

use std::pin::Pin;

use zbus::export::futures_core::Stream;

pub async fn next_item<S: Stream + Unpin>(stream: &mut S) -> Option<S::Item> {
    std::future::poll_fn(|cx| Pin::new(&mut *stream).poll_next(cx)).await
}
