#[cfg(unix)]
use std::fs::File;
#[cfg(unix)]
use std::io;
#[cfg(unix)]
use std::os::fd::{AsRawFd, RawFd};

#[cfg(unix)]
const SANE_CONTROL_CHARS: [(usize, u8); 12] = [
    (libc::VINTR, 3),
    (libc::VQUIT, 28),
    (libc::VERASE, 127),
    (libc::VKILL, 21),
    (libc::VEOF, 4),
    (libc::VSTART, 17),
    (libc::VSTOP, 19),
    (libc::VSUSP, 26),
    (libc::VREPRINT, 18),
    (libc::VWERASE, 23),
    (libc::VLNEXT, 22),
    (libc::VMIN, 1),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TtyCooked {
    AlreadyCooked,
    Repaired,
    Unavailable,
}

#[cfg(unix)]
fn cooked(attrs: &libc::termios) -> bool {
    attrs.c_lflag & (libc::ICANON | libc::ECHO) == (libc::ICANON | libc::ECHO)
}

#[cfg(target_os = "linux")]
const OLCUC: libc::tcflag_t = libc::OLCUC;
#[cfg(all(unix, not(target_os = "linux")))]
const OLCUC: libc::tcflag_t = 0;

#[cfg(unix)]
fn make_sane(attrs: &mut libc::termios) {
    attrs.c_iflag &=
        !(libc::IGNBRK | libc::BRKINT | libc::PARMRK | libc::ISTRIP | libc::INLCR | libc::IGNCR);
    attrs.c_iflag |= libc::ICRNL | libc::IXON;
    attrs.c_oflag &= !(libc::OCRNL | OLCUC | libc::OFILL);
    attrs.c_oflag |= libc::OPOST | libc::ONLCR;
    attrs.c_lflag &= !(libc::ECHONL | libc::ECHOCTL);
    attrs.c_lflag |=
        libc::ISIG | libc::ICANON | libc::ECHO | libc::ECHOE | libc::ECHOK | libc::IEXTEN;
    for (index, value) in SANE_CONTROL_CHARS {
        if let Some(control) = attrs.c_cc.get_mut(index) {
            *control = value;
        }
    }
}

#[cfg(all(unix, target_os = "linux"))]
const STDIN_TTY_PATH: &str = "/proc/self/fd/0";
#[cfg(all(unix, not(target_os = "linux")))]
const STDIN_TTY_PATH: &str = "/dev/fd/0";

#[cfg(unix)]
fn tty() -> Option<File> {
    match File::open("/dev/tty") {
        Ok(tty) => Some(tty),
        Err(_) => File::open(STDIN_TTY_PATH).ok(),
    }
}

#[cfg(unix)]
fn read_attrs(fd: RawFd) -> Option<libc::termios> {
    let mut attrs = std::mem::MaybeUninit::<libc::termios>::uninit();
    // SAFETY: `fd` is a live descriptor borrowed by the caller and `attrs.as_mut_ptr()` is
    // a valid out-parameter for one `termios`; `tcgetattr` initializes every field on success.
    let result = unsafe { libc::tcgetattr(fd, attrs.as_mut_ptr()) };
    if result != 0 {
        return None;
    }
    // SAFETY: the successful `tcgetattr` call above initialized every field of `attrs`.
    Some(unsafe { attrs.assume_init() })
}

#[cfg(unix)]
fn write_attrs(fd: RawFd, attrs: &libc::termios) -> bool {
    // SAFETY: `fd` is live and `attrs` is an initialized `termios` that outlives the call.
    unsafe { libc::tcsetattr(fd, libc::TCSANOW, std::ptr::from_ref(attrs)) == 0 }
}

#[cfg(unix)]
pub fn restart_output() {
    let Some(tty) = tty() else {
        return;
    };
    let fd = tty.as_raw_fd();
    let Some(mut attrs) = read_attrs(fd) else {
        return;
    };
    let restored = attrs;
    attrs.c_iflag &= !libc::IXON;
    if write_attrs(fd, &attrs) {
        let _ = write_attrs(fd, &restored);
    }
}

#[cfg(not(unix))]
pub fn restart_output() {}

#[cfg(unix)]
#[must_use]
pub fn ensure_cooked_tty() -> TtyCooked {
    let Some(tty) = tty() else {
        return TtyCooked::Unavailable;
    };
    let fd = tty.as_raw_fd();
    let Some(mut attrs) = read_attrs(fd) else {
        return TtyCooked::Unavailable;
    };
    if cooked(&attrs) {
        return TtyCooked::AlreadyCooked;
    }
    make_sane(&mut attrs);
    if !write_attrs(fd, &attrs) {
        drop(io::Write::write_all(
            &mut io::stderr(),
            b"Phoenix: a raw terminal could not be repaired.\n",
        ));
        return TtyCooked::Unavailable;
    }
    TtyCooked::Repaired
}

#[cfg(not(unix))]
#[must_use]
pub fn ensure_cooked_tty() -> TtyCooked {
    TtyCooked::Unavailable
}

#[cfg(all(test, unix))]
mod tests {
    use super::*;

    #[cfg(target_os = "linux")]
    fn attrs_with(lflag: libc::tcflag_t) -> libc::termios {
        libc::termios {
            c_iflag: 0,
            c_oflag: 0,
            c_cflag: 0,
            c_lflag: lflag,
            c_line: 0,
            c_cc: [0; libc::NCCS],
            c_ispeed: 0,
            c_ospeed: 0,
        }
    }

    #[cfg(not(target_os = "linux"))]
    fn attrs_with(lflag: libc::tcflag_t) -> libc::termios {
        libc::termios {
            c_iflag: 0,
            c_oflag: 0,
            c_cflag: 0,
            c_lflag: lflag,
            c_cc: [0; libc::NCCS],
            c_ispeed: 0,
            c_ospeed: 0,
        }
    }

    #[test]
    fn cooked_requires_icanon_and_echo() {
        assert!(!cooked(&attrs_with(0)));
        assert!(!cooked(&attrs_with(libc::ICANON)));
        assert!(!cooked(&attrs_with(libc::ECHO)));
        assert!(cooked(&attrs_with(libc::ICANON | libc::ECHO)));
    }

    #[test]
    fn sane_restores_the_line_discipline_and_control_chars() {
        let mut attrs = attrs_with(0);
        attrs.c_iflag = libc::IGNCR | libc::ISTRIP;
        make_sane(&mut attrs);
        assert!(cooked(&attrs));
        assert_eq!(attrs.c_iflag & libc::ICRNL, libc::ICRNL);
        assert_eq!(
            attrs.c_oflag & (libc::OPOST | libc::ONLCR),
            libc::OPOST | libc::ONLCR
        );
        assert_eq!(attrs.c_lflag & libc::ISIG, libc::ISIG);
        assert_eq!(attrs.c_cc[libc::VERASE], 127);
        assert_eq!(attrs.c_cc[libc::VEOF], 4);
        assert_eq!(attrs.c_cc[libc::VMIN], 1);
        assert_eq!(attrs.c_lflag & libc::ECHOCTL, 0);
    }

    #[test]
    fn a_non_tty_descriptor_reports_no_termios_instead_of_failing_unsafely() {
        let (reader, _writer) = io::pipe().expect("create an isolated pipe");
        let fd = reader.as_raw_fd();
        assert!(read_attrs(fd).is_none());
        assert!(!write_attrs(fd, &attrs_with(0)));
    }
}

#[cfg(all(test, not(unix)))]
mod fallback_tests {
    use super::*;

    #[test]
    fn a_platform_without_a_tty_is_unavailable_and_restart_is_a_noop() {
        assert_eq!(ensure_cooked_tty(), TtyCooked::Unavailable);
        restart_output();
    }
}
