use std::sync::{Arc, Mutex};

use crate::utils_inner::h2_classify::classify_h2_error;
use crate::utils_inner::stream_failure::H2Failure;

const H2_FRAME_HEADER_LEN: usize = 9;
const H2_FRAME_GOAWAY: u8 = 0x7;

#[derive(Default)]
struct GoAwayTracker {
    header: [u8; H2_FRAME_HEADER_LEN],
    header_filled: usize,
    payload_remaining: usize,
    tracking_goaway: bool,
    goaway_prefix: Vec<u8>,
    last_goaway_code: Option<u32>,
}

impl GoAwayTracker {
    fn observe(&mut self, chunk: &[u8]) {
        let mut rest = chunk;
        loop {
            if self.header_filled < H2_FRAME_HEADER_LEN {
                let take = rest.len().min(H2_FRAME_HEADER_LEN - self.header_filled);
                let header_end = self.header_filled + take;
                let (Some(header_slot), Some(source)) = (
                    self.header.get_mut(self.header_filled..header_end),
                    rest.get(..take),
                ) else {
                    return;
                };
                header_slot.copy_from_slice(source);
                self.header_filled += take;
                rest = rest.get(take..).unwrap_or_default();
                if self.header_filled < H2_FRAME_HEADER_LEN {
                    return;
                }
                let frame_type = self.header.get(3).copied().unwrap_or(0);
                let stream_id = u32::from_be_bytes([
                    self.header.get(5).copied().unwrap_or(0),
                    self.header.get(6).copied().unwrap_or(0),
                    self.header.get(7).copied().unwrap_or(0),
                    self.header.get(8).copied().unwrap_or(0),
                ]) & 0x7FFF_FFFF;
                let length = u32::from_be_bytes([
                    0,
                    self.header.first().copied().unwrap_or(0),
                    self.header.get(1).copied().unwrap_or(0),
                    self.header.get(2).copied().unwrap_or(0),
                ]);
                self.payload_remaining = usize::try_from(length).unwrap_or(0);
                self.tracking_goaway = frame_type == H2_FRAME_GOAWAY && stream_id == 0;
                self.goaway_prefix.clear();
            }
            if self.payload_remaining == 0 {
                self.header_filled = 0;
                continue;
            }
            let take = rest.len().min(self.payload_remaining);
            let consumed = rest.get(..take).unwrap_or_default();
            if self.tracking_goaway && self.goaway_prefix.len() < 8 {
                let need = 8 - self.goaway_prefix.len();
                self.goaway_prefix.extend_from_slice(
                    consumed.get(..consumed.len().min(need)).unwrap_or_default(),
                );
                if self.goaway_prefix.len() == 8 {
                    self.last_goaway_code = self
                        .goaway_prefix
                        .get(4..8)
                        .and_then(|bytes| <[u8; 4]>::try_from(bytes).ok())
                        .map(u32::from_be_bytes);
                }
            }
            self.payload_remaining -= take;
            rest = rest.get(take..).unwrap_or_default();
            if rest.is_empty() {
                return;
            }
            if self.payload_remaining == 0 {
                self.header_filled = 0;
            }
        }
    }
}

#[derive(Clone, Default)]
pub(crate) struct GoAwayObserver {
    inner: Arc<Mutex<GoAwayTracker>>,
}

impl GoAwayObserver {
    fn last_goaway_code(&self) -> Option<u32> {
        self.inner
            .lock()
            .map_or(None, |tracker| tracker.last_goaway_code)
    }

    pub(crate) fn classify_mid_body(&self, error: &h2::Error) -> H2Failure {
        if let Some(code) = self.last_goaway_code() {
            return H2Failure::SessionClosed { code };
        }
        classify_h2_error(error)
    }
}

pub(crate) struct TrackedReadHalf {
    inner: tokio::net::tcp::OwnedReadHalf,
    observer: GoAwayObserver,
}

impl TrackedReadHalf {
    pub(crate) fn new(inner: tokio::net::tcp::OwnedReadHalf) -> (Self, GoAwayObserver) {
        let observer = GoAwayObserver::default();
        (
            Self {
                inner,
                observer: observer.clone(),
            },
            observer,
        )
    }
}

impl tokio::io::AsyncRead for TrackedReadHalf {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        let filled_before = buf.filled().len();
        let poll = std::pin::Pin::new(&mut self.inner).poll_read(cx, buf);
        if let std::task::Poll::Ready(Ok(())) = &poll {
            if let Ok(mut tracker) = self.observer.inner.lock() {
                tracker.observe(buf.filled().get(filled_before..).unwrap_or_default());
            }
        }
        poll
    }
}

pub(crate) struct TrackedStream {
    read: TrackedReadHalf,
    write: tokio::net::tcp::OwnedWriteHalf,
}

impl TrackedStream {
    pub(crate) fn new(read: TrackedReadHalf, write: tokio::net::tcp::OwnedWriteHalf) -> Self {
        Self { read, write }
    }
}

impl tokio::io::AsyncRead for TrackedStream {
    fn poll_read(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &mut tokio::io::ReadBuf<'_>,
    ) -> std::task::Poll<std::io::Result<()>> {
        std::pin::Pin::new(&mut self.read).poll_read(cx, buf)
    }
}

impl tokio::io::AsyncWrite for TrackedStream {
    fn poll_write(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
        buf: &[u8],
    ) -> std::task::Poll<Result<usize, std::io::Error>> {
        std::pin::Pin::new(&mut self.write).poll_write(cx, buf)
    }

    fn poll_flush(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        std::pin::Pin::new(&mut self.write).poll_flush(cx)
    }

    fn poll_shutdown(
        mut self: std::pin::Pin<&mut Self>,
        cx: &mut std::task::Context<'_>,
    ) -> std::task::Poll<Result<(), std::io::Error>> {
        std::pin::Pin::new(&mut self.write).poll_shutdown(cx)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(ftype: u8, flags: u8, stream_id: u32, payload: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        out.extend_from_slice(
            &u32::try_from(payload.len())
                .unwrap_or(u32::MAX)
                .to_be_bytes()[1..],
        );
        out.push(ftype);
        out.push(flags);
        out.extend_from_slice(&stream_id.to_be_bytes());
        out.extend_from_slice(payload);
        out
    }

    #[test]
    fn tracks_goaway_across_chunk_boundaries() {
        let observer = GoAwayObserver::default();
        let mut tracker = observer.inner.lock().unwrap();
        let mut wire = Vec::new();
        wire.extend_from_slice(&frame(0x1, 0x4, 1, &[0x88]));
        wire.extend_from_slice(&frame(0x0, 0x0, 1, &[0u8; 16]));
        let mut goaway_payload = Vec::new();
        goaway_payload.extend_from_slice(&1u32.to_be_bytes());
        goaway_payload.extend_from_slice(&1u32.to_be_bytes());
        wire.extend_from_slice(&frame(0x7, 0x0, 0, &goaway_payload));
        let mut rest = wire.as_slice();
        while !rest.is_empty() {
            let take = rest.len().min(7);
            tracker.observe(&rest[..take]);
            rest = &rest[take..];
        }
        assert_eq!(tracker.last_goaway_code, Some(1));
    }

    #[test]
    fn ignores_non_connection_frames() {
        let observer = GoAwayObserver::default();
        {
            let mut tracker = observer.inner.lock().unwrap();
            let wire = frame(0x7, 0x0, 3, &[0u8; 8]);
            tracker.observe(&wire);
            assert_eq!(tracker.last_goaway_code, None);
        }
        let error = h2::Error::from(h2::Reason::PROTOCOL_ERROR);
        assert_eq!(observer.classify_mid_body(&error), H2Failure::Protocol);
    }
}
