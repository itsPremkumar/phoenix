#[derive(Debug, Clone)]
#[allow(dead_code)]
pub(crate) struct EventStreamMessage {
    pub message_type: Option<String>,
    pub event_type: Option<String>,
    pub exception_type: Option<String>,
    pub payload: Vec<u8>,
}

#[derive(Debug, Default)]
pub(crate) struct EventStreamDecoder {
    buffer: Vec<u8>,
}

fn crc32(bytes: &[u8]) -> u32 {
    let mut table = [0u32; 256];
    for (i, entry) in table.iter_mut().enumerate() {
        let mut value = u32::try_from(i).unwrap_or(0);
        for _ in 0..8 {
            value = if value & 1 != 0 {
                (value >> 1) ^ 0xEDB8_8320
            } else {
                value >> 1
            };
        }
        *entry = value;
    }
    let mut crc = 0xFFFF_FFFFu32;
    for byte in bytes {
        let index = usize::try_from((crc ^ u32::from(*byte)) & 0xFF).unwrap_or(0);
        crc = table.get(index).copied().unwrap_or(0) ^ (crc >> 8);
    }
    !crc
}

fn read_u16(bytes: &[u8]) -> u16 {
    bytes
        .get(..2)
        .and_then(|slice| <[u8; 2]>::try_from(slice).ok())
        .map_or(0, u16::from_be_bytes)
}

fn read_u32(bytes: &[u8]) -> u32 {
    bytes
        .get(..4)
        .and_then(|slice| <[u8; 4]>::try_from(slice).ok())
        .map_or(0, u32::from_be_bytes)
}

fn parse_headers(bytes: &[u8]) -> Vec<(String, Option<String>)> {
    let mut headers = Vec::new();
    let mut offset = 0usize;
    while offset + 2 <= bytes.len() {
        let name_len = usize::from(bytes.get(offset).copied().unwrap_or(0));
        if offset + 1 + name_len > bytes.len() {
            break;
        }
        let name_start = offset + 1;
        let name = bytes
            .get(name_start..name_start + name_len)
            .map_or_else(String::new, |slice| {
                String::from_utf8_lossy(slice).to_string()
            });
        offset = name_start + name_len;
        if offset >= bytes.len() {
            break;
        }
        let value_type = bytes.get(offset).copied().unwrap_or(0);
        offset += 1;
        let value = match value_type {
            0 => Some("true".to_string()),
            1 => Some("false".to_string()),
            2 | 3 => {
                offset += 1;
                None
            }
            4 | 5 => {
                offset += 2;
                None
            }
            6 => {
                if offset + 2 > bytes.len() {
                    break;
                }
                let len = usize::from(read_u16(bytes.get(offset..).unwrap_or_default()));
                offset += 2 + len;
                None
            }
            7 => {
                if offset + 2 > bytes.len() {
                    break;
                }
                let len = usize::from(read_u16(bytes.get(offset..).unwrap_or_default()));
                offset += 2;
                if offset + len > bytes.len() {
                    break;
                }
                let value = bytes
                    .get(offset..offset + len)
                    .map_or_else(String::new, |slice| {
                        String::from_utf8_lossy(slice).to_string()
                    });
                offset += len;
                Some(value)
            }
            8 => {
                offset += 4;
                None
            }
            9 => {
                offset += 8;
                None
            }
            10 | 11 => {
                offset += 16;
                None
            }
            _ => break,
        };
        headers.push((name, value));
    }
    headers
}

impl EventStreamDecoder {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn push(&mut self, bytes: &[u8]) -> Vec<EventStreamMessage> {
        self.buffer.extend_from_slice(bytes);
        let mut messages = Vec::new();
        while self.buffer.len() >= 16 {
            let total_len = usize::try_from(read_u32(&self.buffer)).unwrap_or(0);
            if total_len < 16 {
                self.buffer.clear();
                break;
            }
            if self.buffer.len() < total_len {
                break;
            }
            let headers_len =
                usize::try_from(read_u32(self.buffer.get(4..).unwrap_or_default())).unwrap_or(0);
            let prelude_crc = read_u32(self.buffer.get(8..).unwrap_or_default());
            if crc32(self.buffer.get(..8).unwrap_or_default()) != prelude_crc {
                self.buffer.clear();
                break;
            }
            let message = self.buffer.get(..total_len).unwrap_or_default();
            let message_crc = read_u32(message.get(total_len - 4..).unwrap_or_default());
            if crc32(message.get(..total_len - 4).unwrap_or_default()) != message_crc {
                self.buffer.drain(..total_len);
                continue;
            }
            if headers_len > total_len - 16 {
                self.buffer.drain(..total_len);
                continue;
            }
            let headers = parse_headers(message.get(12..12 + headers_len).unwrap_or_default());
            let payload = message
                .get(12 + headers_len..total_len - 4)
                .unwrap_or_default()
                .to_vec();
            let header = |name: &str| {
                headers
                    .iter()
                    .find(|(key, _)| key == name)
                    .and_then(|(_, value)| value.clone())
            };
            messages.push(EventStreamMessage {
                message_type: header(":message-type"),
                event_type: header(":event-type"),
                exception_type: header(":exception-type"),
                payload,
            });
            self.buffer.drain(..total_len);
        }
        messages
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn frame(event_type: &str, payload: &[u8]) -> Vec<u8> {
        let mut headers = Vec::new();
        let mut push_header = |name: &str, value: &str| {
            headers.push(u8::try_from(name.len()).unwrap_or(u8::MAX));
            headers.extend_from_slice(name.as_bytes());
            headers.push(7);
            headers
                .extend_from_slice(&u16::try_from(value.len()).unwrap_or(u16::MAX).to_be_bytes());
            headers.extend_from_slice(value.as_bytes());
        };
        push_header(":message-type", "event");
        push_header(":content-type", "application/json");
        push_header(":event-type", event_type);
        let headers_len = headers.len();
        headers.extend_from_slice(payload);
        raw_frame(headers_len, &headers)
    }

    fn raw_frame(headers_len: usize, body: &[u8]) -> Vec<u8> {
        let mut message = Vec::new();
        let total_len = 12 + body.len() + 4;
        message.extend_from_slice(&u32::try_from(total_len).unwrap_or(u32::MAX).to_be_bytes());
        message.extend_from_slice(&u32::try_from(headers_len).unwrap_or(u32::MAX).to_be_bytes());
        message.extend_from_slice(&crc32(message.get(..8).unwrap_or_default()).to_be_bytes());
        message.extend_from_slice(body);
        message.extend_from_slice(&crc32(&message).to_be_bytes());
        message
    }

    #[test]
    fn decodes_framed_messages_across_chunk_boundaries() {
        let frame1 = frame("messageStart", br#"{"messageStart":{"role":"assistant"}}"#);
        let mut frame2 = frame("metadata", br#"{"metadata":{"usage":{"inputTokens":5}}}"#);
        let split = frame2.len().div_euclid(2);
        let tail2 = frame2.split_off(split);

        let mut decoder = EventStreamDecoder::new();
        let mut all: Vec<EventStreamMessage> = Vec::new();
        all.extend(decoder.push(&frame1));
        all.extend(decoder.push(&frame2));
        all.extend(decoder.push(&tail2));

        assert_eq!(all.len(), 2);
        assert_eq!(all[0].event_type.as_deref(), Some("messageStart"));
        assert_eq!(
            String::from_utf8_lossy(&all[0].payload),
            r#"{"messageStart":{"role":"assistant"}}"#
        );
        assert_eq!(all[1].event_type.as_deref(), Some("metadata"));
    }

    #[test]
    fn string_header_overrunning_the_section_stops_header_parsing() {
        let mut stream = raw_frame(4, &[0, 7, 255, 126]);
        stream.extend(frame("metadata", b"{}"));
        let messages = EventStreamDecoder::new().push(&stream);
        let decoded: Vec<_> = messages
            .iter()
            .map(|m| (m.event_type.as_deref(), m.payload.as_slice()))
            .collect();
        assert_eq!(decoded, [(None, &b""[..]), (Some("metadata"), &b"{}"[..])]);
    }

    #[test]
    fn frame_whose_headers_len_overruns_it_is_skipped() {
        let mut stream = raw_frame(0xFF7E, &[]);
        stream.extend(frame("metadata", b"{}"));
        let messages = EventStreamDecoder::new().push(&stream);
        let decoded: Vec<_> = messages
            .iter()
            .map(|m| (m.event_type.as_deref(), m.payload.as_slice()))
            .collect();
        assert_eq!(decoded, [(Some("metadata"), &b"{}"[..])]);
    }

    #[test]
    fn crc32_matches_reference_value() {
        assert_eq!(crc32(b"123456789"), 0xCBF4_3926);
    }
}
