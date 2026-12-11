use crate::node::{Chunk, Node};
use anyhow::Result;
use futures_util::stream::{self, Stream};
use std::pin::Pin;
use tokio::sync::mpsc::Receiver;

pub use futures_util::StreamExt;

#[pin_project::pin_project]
pub struct IndexingStream<T: Chunk> {
    #[pin]
    pub(crate) inner: Pin<Box<dyn Stream<Item = Result<Node<T>>> + Send>>,
}

impl<T: Chunk> Stream for IndexingStream<T> {
    type Item = Result<Node<T>>;

    fn poll_next(
        self: Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Option<Self::Item>> {
        let this = self.project();
        this.inner.poll_next(cx)
    }
}

impl<T: Chunk> From<Vec<Result<Node<T>>>> for IndexingStream<T> {
    fn from(value: Vec<Result<Node<T>>>) -> Self {
        IndexingStream::iter(value)
    }
}

impl<T: Chunk> From<Vec<Node<T>>> for IndexingStream<T> {
    fn from(value: Vec<Node<T>>) -> Self {
        IndexingStream::from_nodes(value)
    }
}

impl<T: Chunk> From<Result<Vec<Node<T>>>> for IndexingStream<T> {
    fn from(value: Result<Vec<Node<T>>>) -> Self {
        match value {
            Ok(nodes) => IndexingStream::iter(nodes.into_iter().map(Ok)),
            Err(err) => IndexingStream::iter(vec![Err(err)]),
        }
    }
}

impl<T: Chunk> From<Pin<Box<dyn Stream<Item = Result<Node<T>>> + Send>>> for IndexingStream<T> {
    fn from(value: Pin<Box<dyn Stream<Item = Result<Node<T>>> + Send>>) -> Self {
        IndexingStream { inner: value }
    }
}

impl<T: Chunk> From<Receiver<Result<Node<T>>>> for IndexingStream<T> {
    fn from(value: Receiver<Result<Node<T>>>) -> Self {
        IndexingStream {
            inner: tokio_stream::wrappers::ReceiverStream::new(value).boxed(),
        }
    }
}

impl<T: Chunk> From<anyhow::Error> for IndexingStream<T> {
    fn from(err: anyhow::Error) -> Self {
        IndexingStream::iter(vec![Err(err)])
    }
}

impl<T: Chunk> IndexingStream<T> {
    pub fn empty() -> Self {
        IndexingStream {
            inner: stream::empty().boxed(),
        }
    }

    pub fn iter<I>(iter: I) -> Self
    where
        I: IntoIterator<Item = Result<Node<T>>> + Send + 'static,
        <I as IntoIterator>::IntoIter: Send,
    {
        IndexingStream {
            inner: stream::iter(iter).boxed(),
        }
    }

    pub fn from_nodes(nodes: Vec<Node<T>>) -> Self {
        IndexingStream::iter(nodes.into_iter().map(Ok))
    }
}
