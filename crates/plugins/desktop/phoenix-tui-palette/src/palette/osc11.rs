pub const OSC11_QUERY_TIMEOUT: std::time::Duration = std::time::Duration::from_millis(120);

#[cfg_attr(not(unix), allow(dead_code))]
const OSC11_QUERY: &[u8] = b"\x1b]11;?\x1b\\";

#[cfg_attr(not(unix), allow(dead_code))]
#[must_use]
pub fn parse_osc11_reply(reply: &str) -> Option<(u8, u8, u8)> {
    if let Some(idx) = reply.find("rgb:") {
        return parse_slash_separated(&reply[idx + 4..]);
    }
    if let Some(idx) = reply.find('#') {
        return parse_hash_hex(&reply[idx + 1..]);
    }
    None
}

#[cfg_attr(not(unix), allow(dead_code))]
fn parse_slash_separated(spec: &str) -> Option<(u8, u8, u8)> {
    let spec: String = spec
        .chars()
        .take_while(|c| c.is_ascii_hexdigit() || *c == '/')
        .collect();
    let mut parts = spec.split('/');
    let r = scale_hex_channel(parts.next()?)?;
    let g = scale_hex_channel(parts.next()?)?;
    let b = scale_hex_channel(parts.next()?)?;
    if parts.next().is_some() {
        return None;
    }
    Some((r, g, b))
}

#[cfg_attr(not(unix), allow(dead_code))]
fn parse_hash_hex(spec: &str) -> Option<(u8, u8, u8)> {
    let digits: String = spec.chars().take_while(char::is_ascii_hexdigit).collect();
    if !digits.len().is_multiple_of(3) || digits.is_empty() || digits.len() > 12 {
        return None;
    }
    let width = digits.len() / 3;
    let r = scale_hex_channel(&digits[..width])?;
    let g = scale_hex_channel(&digits[width..width * 2])?;
    let b = scale_hex_channel(&digits[width * 2..])?;
    Some((r, g, b))
}

#[cfg_attr(not(unix), allow(dead_code))]
fn scale_hex_channel(digits: &str) -> Option<u8> {
    if digits.is_empty() || digits.len() > 4 || !digits.chars().all(|c| c.is_ascii_hexdigit()) {
        return None;
    }
    let value = u32::from_str_radix(digits, 16).ok()?;
    let max = (1u32 << (4 * digits.len() as u32)) - 1;
    Some(((value * 255 + max / 2) / max) as u8)
}

#[must_use]
pub fn query_terminal_background(timeout: std::time::Duration) -> Option<(u8, u8, u8)> {
    let reply = query_terminal(OSC11_QUERY, timeout)?;
    parse_osc11_reply(&String::from_utf8_lossy(&reply))
}

#[cfg(unix)]
pub fn query_terminal(query: &[u8], timeout: std::time::Duration) -> Option<Vec<u8>> {
    query_terminal_inner(query, timeout, false)
}

#[cfg(unix)]
pub fn query_terminal_csi(query: &[u8], timeout: std::time::Duration) -> Option<Vec<u8>> {
    query_terminal_inner(query, timeout, true)
}

const MAX_REPLY_BYTES: usize = 128;

pub const MAX_CARRIED_BYTES: usize = 4096;

static CARRIED_TYPE_AHEAD: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());
static CONSUMED_UNREPLAYABLE: std::sync::Mutex<Vec<u8>> = std::sync::Mutex::new(Vec::new());

#[cfg_attr(not(unix), allow(dead_code))]
pub fn carry_typed_ahead(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    let Ok(mut carried) = CARRIED_TYPE_AHEAD.lock() else {
        note_consumed_unreplayable(bytes);
        return;
    };
    let room = MAX_CARRIED_BYTES.saturating_sub(carried.len());
    let (keep, overflow) = bytes.split_at(room.min(bytes.len()));
    carried.extend_from_slice(keep);
    drop(carried);
    note_consumed_unreplayable(overflow);
}

pub fn note_consumed_unreplayable(bytes: &[u8]) {
    if bytes.is_empty() {
        return;
    }
    if let Ok(mut dropped) = CONSUMED_UNREPLAYABLE.lock() {
        let room = MAX_CARRIED_BYTES.saturating_sub(dropped.len());
        dropped.extend_from_slice(&bytes[..room.min(bytes.len())]);
    }
}

pub fn take_carried_type_ahead() -> Vec<u8> {
    CARRIED_TYPE_AHEAD
        .lock()
        .map(|mut carried| std::mem::take(&mut *carried))
        .unwrap_or_default()
}

pub fn take_consumed_unreplayable() -> Vec<u8> {
    CONSUMED_UNREPLAYABLE
        .lock()
        .map(|mut dropped| std::mem::take(&mut *dropped))
        .unwrap_or_default()
}

#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ProbeStep {
    Continue,
    Done,
    AwaitStringTerminator,
    Overflow,
}

#[cfg_attr(not(unix), allow(dead_code))]
#[derive(Debug)]
pub(crate) struct ProbeSplit<'a> {
    introducer: &'a [u8],
    stop_at_csi_final: bool,
    carried: Vec<u8>,
    undecided: Vec<u8>,
    reply: Vec<u8>,
    in_reply: bool,
}

#[cfg_attr(not(unix), allow(dead_code))]
impl<'a> ProbeSplit<'a> {
    pub(crate) fn for_query(query: &'a [u8], stop_at_csi_final: bool) -> Self {
        Self {
            introducer: if query.len() >= 2 && query[0] == 0x1b {
                &query[..2]
            } else {
                &[]
            },
            stop_at_csi_final,
            carried: Vec::new(),
            undecided: Vec::new(),
            reply: Vec::new(),
            in_reply: false,
        }
    }

    pub(crate) fn feed(&mut self, byte: u8) -> ProbeStep {
        if !self.in_reply {
            self.feed_before_reply(byte);
            if self.carried.len() >= MAX_CARRIED_BYTES {
                return ProbeStep::Overflow;
            }
            return ProbeStep::Continue;
        }
        if byte == 0x07 {
            return ProbeStep::Done;
        }
        if byte == 0x1b {
            return ProbeStep::AwaitStringTerminator;
        }
        self.reply.push(byte);
        if self.stop_at_csi_final
            && self.reply.len() >= 3
            && self.reply[0] == 0x1b
            && self.reply[1] == b'['
            && (0x40..=0x7e).contains(&byte)
        {
            return ProbeStep::Done;
        }
        if self.reply.len() >= MAX_REPLY_BYTES {
            return ProbeStep::Overflow;
        }
        ProbeStep::Continue
    }

    fn feed_before_reply(&mut self, byte: u8) {
        if self.undecided.is_empty() {
            if byte == 0x1b && !self.introducer.is_empty() {
                self.undecided.push(byte);
            } else {
                self.carried.push(byte);
            }
            return;
        }
        self.undecided.push(byte);
        if self.introducer.starts_with(&self.undecided) {
            if self.undecided.len() == self.introducer.len() {
                self.in_reply = true;
                self.reply = std::mem::take(&mut self.undecided);
            }
            return;
        }
        let restarts = byte == 0x1b;
        if restarts {
            self.undecided.pop();
        }
        self.carried.append(&mut self.undecided);
        if restarts {
            self.undecided.push(byte);
        }
    }

    pub(crate) fn finish_string_terminator(&mut self, byte: u8) {
        if byte != b'\\' {
            self.carried.push(byte);
        }
    }

    pub(crate) fn finish(mut self) -> (Vec<u8>, Vec<u8>) {
        self.carried.append(&mut self.undecided);
        (self.reply, self.carried)
    }
}

#[cfg(unix)]
fn query_terminal_inner(
    query: &[u8],
    timeout: std::time::Duration,
    stop_at_csi_final: bool,
) -> Option<Vec<u8>> {
    use std::io::IsTerminal;
    use std::io::Write;
    use std::os::fd::AsFd;

    let stdin = std::io::stdin();
    let stdout = std::io::stdout();

    let both_tty = stdin.is_terminal() && stdout.is_terminal();
    if !both_tty {
        return None;
    }

    {
        let mut out = stdout.lock();
        out.write_all(query).ok()?;
        out.flush().ok()?;
    }

    // A duplicated descriptor reads the terminal without consuming stdin's buffer.
    let mut reader = std::fs::File::from(stdin.as_fd().try_clone_to_owned().ok()?);
    let (answered, reply, carried) =
        read_terminal_reply(&mut reader, query, timeout, stop_at_csi_final);
    carry_typed_ahead(&carried);
    if !answered {
        note_consumed_unreplayable(&reply);
        return None;
    }
    Some(reply)
}

#[cfg(unix)]
fn read_terminal_reply<R: std::io::Read + std::os::fd::AsFd>(
    reader: &mut R,
    query: &[u8],
    timeout: std::time::Duration,
    stop_at_csi_final: bool,
) -> (bool, Vec<u8>, Vec<u8>) {
    use std::time::Instant;

    let deadline = Instant::now() + timeout;
    let mut split = ProbeSplit::for_query(query, stop_at_csi_final);
    let answered = loop {
        let Some(byte) = read_terminal_byte(reader, deadline) else {
            break false;
        };
        match split.feed(byte) {
            ProbeStep::Continue => {}
            ProbeStep::Done => break true,
            ProbeStep::Overflow => break false,
            ProbeStep::AwaitStringTerminator => {
                let terminator_deadline = Instant::now() + std::time::Duration::from_millis(5);
                if let Some(byte) = read_terminal_byte(reader, terminator_deadline) {
                    split.finish_string_terminator(byte);
                }
                break true;
            }
        }
    };

    let (reply, carried) = split.finish();
    (answered, reply, carried)
}

#[cfg(unix)]
fn read_terminal_byte<R: std::io::Read + std::os::fd::AsFd>(
    reader: &mut R,
    deadline: std::time::Instant,
) -> Option<u8> {
    loop {
        let remaining = deadline.saturating_duration_since(std::time::Instant::now());
        if remaining.is_zero() || !wait_readable(reader.as_fd(), remaining) {
            return None;
        }
        let mut byte = [0u8; 1];
        match reader.read(&mut byte) {
            Ok(1) => return Some(byte[0]),
            Ok(_) => return None,
            Err(error) if error.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None,
        }
    }
}

#[cfg(test)]
#[path = "osc11_tests.rs"]
mod tests;

#[cfg(any(unix, test))]
fn poll_timeout_millis(timeout: std::time::Duration) -> i32 {
    i32::try_from(timeout.as_millis())
        .unwrap_or(i32::MAX)
        .max(1)
}

#[cfg(unix)]
fn wait_readable(fd: std::os::fd::BorrowedFd<'_>, timeout: std::time::Duration) -> bool {
    let mut pollfds = [rustix::event::PollFd::new(&fd, rustix::event::PollFlags::IN)];
    let millis = poll_timeout_millis(timeout);
    // rustix 1.1.6: `Timespec { tv_sec: Secs, tv_nsec: Nsecs }`, and
    // `PollFd::new`/`poll`/`revents` are safe functions.
    let timespec = rustix::event::Timespec {
        tv_sec: i64::from(millis / 1000),
        tv_nsec: rustix::event::Nsecs::try_from(i64::from(millis % 1000) * 1_000_000).unwrap_or(0),
    };
    rustix::event::poll(&mut pollfds, Some(&timespec))
        .is_ok_and(|ready| ready > 0 && pollfds[0].revents().contains(rustix::event::PollFlags::IN))
}

#[cfg(not(unix))]
pub fn query_terminal(_query: &[u8], _timeout: std::time::Duration) -> Option<Vec<u8>> {
    None
}

#[cfg(not(unix))]
pub fn query_terminal_csi(_query: &[u8], _timeout: std::time::Duration) -> Option<Vec<u8>> {
    None
}
