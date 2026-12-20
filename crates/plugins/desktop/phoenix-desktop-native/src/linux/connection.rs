//! The shared X11 connection and its lifecycle.
//!
//! One [`X11Client`] is shared by the driver and the accessibility backend of
//! this process through [`X11Connection::shared`]. The connection is opened
//! lazily on first use: constructing the plugin never fails, and every
//! operation reports a typed [`DesktopError`] when no display can be reached.
//!
//! A transport or protocol failure drops the cached connection and clears the
//! reported capabilities, so the next operation reconnects instead of reusing
//! a broken socket. When the last user of the shared handle is dropped, the
//! connection closes with it.

use std::env;
use std::sync::atomic::{AtomicU8, Ordering};
use std::sync::{Arc, Mutex, OnceLock, PoisonError, Weak};

use phoenix_desktop_types::{Capabilities, DesktopError};
use x11rb::connection::{Connection, RequestConnection};
use x11rb::cookie::Cookie;
use x11rb::errors::{ConnectError, ConnectionError, ReplyError, ReplyOrIdError};
use x11rb::protocol::randr;
use x11rb::protocol::shm;
use x11rb::protocol::xproto::{Atom, ConnectionExt as XprotoExt, Screen, Window};
use x11rb::protocol::xtest;
use x11rb::protocol::xtest::ConnectionExt as XtestExt;
use x11rb::protocol::ErrorKind;
use x11rb::rust_connection::RustConnection;
use x11rb::x11_utils::TryParse;

use super::capability::{self, CapabilitySet};

/// Atoms this backend looks up once per connection.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Atoms {
    /// `_NET_ACTIVE_WINDOW`, the EWMH active-window property of the root.
    pub(crate) net_active_window: Atom,
    /// `_NET_WM_NAME`, the UTF-8 window title.
    pub(crate) net_wm_name: Atom,
    /// `UTF8_STRING`, the type of `_NET_WM_NAME`.
    pub(crate) utf8_string: Atom,
}

impl Atoms {
    /// Intern every atom on `connection`.
    fn intern(connection: &RustConnection) -> Result<Self, DesktopError> {
        Ok(Self {
            net_active_window: intern(connection, b"_NET_ACTIVE_WINDOW")?,
            net_wm_name: intern(connection, b"_NET_WM_NAME")?,
            utf8_string: intern(connection, b"UTF8_STRING")?,
        })
    }
}

/// Intern one atom.
fn intern(connection: &RustConnection, name: &[u8]) -> Result<Atom, DesktopError> {
    let cookie = connection
        .intern_atom(false, name)
        .map_err(|error| connection_error("atom interning", &error))?;
    let reply = cookie
        .reply()
        .map_err(|error| reply_error("atom interning", &error))?;
    Ok(reply.atom)
}

/// Extensions this backend can use on the connected server.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct Extensions {
    /// `RandR` is available for monitor enumeration.
    pub(crate) randr: bool,
    /// MIT-SHM is available for capture.
    pub(crate) shm: bool,
    /// XTEST is available for synthetic input.
    pub(crate) xtest: bool,
}

impl Extensions {
    /// Probe the server; a missing or failing extension is simply absent.
    fn probe(connection: &RustConnection) -> Self {
        Self {
            randr: has_extension(connection, randr::X11_EXTENSION_NAME),
            shm: has_extension(connection, shm::X11_EXTENSION_NAME),
            xtest: has_extension(connection, xtest::X11_EXTENSION_NAME) && xtest_usable(connection),
        }
    }
}

/// True when the server advertises `name`.
fn has_extension(connection: &RustConnection, name: &'static str) -> bool {
    match connection.extension_information(name) {
        Ok(info) => info.is_some(),
        Err(error) => {
            tracing::debug!(?error, extension = name, "X11 extension probing failed");
            false
        }
    }
}

/// True when XTEST answers its version request.
fn xtest_usable(connection: &RustConnection) -> bool {
    let reply = match connection.xtest_get_version(2, 2) {
        Ok(cookie) => cookie.reply(),
        Err(error) => Err(ReplyError::from(error)),
    };
    match reply {
        Ok(reply) => {
            tracing::debug!(
                major = reply.major_version,
                minor = reply.minor_version,
                "XTEST is available"
            );
            true
        }
        Err(error) => {
            tracing::debug!(?error, "XTEST is not usable");
            false
        }
    }
}

/// An open connection to one X server and the state cached on it.
#[derive(Debug)]
pub(crate) struct X11Client {
    connection: RustConnection,
    screen_num: usize,
    root: Window,
    atoms: Atoms,
    extensions: Extensions,
}

impl X11Client {
    /// Connect to the display named by `DISPLAY`.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::Unsupported`] when `DISPLAY` is absent or
    /// malformed and [`DesktopError::Io`] when the server cannot be reached.
    pub(crate) fn connect() -> Result<Self, DesktopError> {
        let display = display_name()?;
        Self::connect_to(&display)
    }

    /// Connect to `display`, for example `:0`.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::Unsupported`] when the display name is
    /// malformed and [`DesktopError::Io`] when the server cannot be reached.
    pub(crate) fn connect_to(display: &str) -> Result<Self, DesktopError> {
        let (connection, screen_num) =
            x11rb::connect(Some(display)).map_err(|error| connect_error(display, &error))?;
        let root = connection
            .setup()
            .roots
            .get(screen_num)
            .map(|screen| screen.root)
            .ok_or_else(|| {
                DesktopError::Unsupported(format!(
                    "the X11 display `{display}` has no screen {screen_num}"
                ))
            })?;
        let atoms = Atoms::intern(&connection)?;
        let extensions = Extensions::probe(&connection);
        Ok(Self {
            connection,
            screen_num,
            root,
            atoms,
            extensions,
        })
    }

    /// The underlying connection.
    pub(crate) fn connection(&self) -> &RustConnection {
        &self.connection
    }

    /// The root window of the default screen.
    pub(crate) fn root(&self) -> Window {
        self.root
    }

    /// The index of the default screen.
    pub(crate) fn screen_num(&self) -> usize {
        self.screen_num
    }

    /// The atoms interned on this connection.
    pub(crate) fn atoms(&self) -> Atoms {
        self.atoms
    }

    /// The extensions available on this connection.
    pub(crate) fn extensions(&self) -> Extensions {
        self.extensions
    }

    /// The default screen's description.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError::Unsupported`] when the server no longer
    /// describes the screen this connection was opened on.
    pub(crate) fn screen(&self) -> Result<&Screen, DesktopError> {
        self.connection
            .setup()
            .roots
            .get(self.screen_num)
            .ok_or_else(|| {
                DesktopError::Unsupported(format!(
                    "the X11 display has no screen {}",
                    self.screen_num
                ))
            })
    }

    /// The capability flags this connection actually serves.
    fn capability_bits(&self) -> u8 {
        CapabilitySet::NONE
            .with(capability::CAPTURE, true)
            .with(capability::INPUT, self.extensions.xtest)
            .bits()
    }
}

/// The `DISPLAY` value of this process.
fn display_name() -> Result<String, DesktopError> {
    match env::var("DISPLAY") {
        Ok(display) if !display.trim().is_empty() => Ok(display),
        Ok(_) | Err(_) => Err(DesktopError::Unsupported(
            "the X11 display is not configured: set DISPLAY (for example `:0`) or start a session with a display"
                .into(),
        )),
    }
}

/// Map a connection failure at open time to a typed desktop error.
fn connect_error(display: &str, error: &ConnectError) -> DesktopError {
    match error {
        ConnectError::DisplayParsingError(reason) => DesktopError::Unsupported(format!(
            "the X11 display `{display}` is not valid: {reason}; set DISPLAY to a working X server (for example `:0`)"
        )),
        ConnectError::InvalidScreen => DesktopError::Unsupported(format!(
            "the X11 display `{display}` has no usable screen"
        )),
        ConnectError::IoError(io) => DesktopError::Io(std::io::Error::new(
            io.kind(),
            format!("connecting to the X11 display `{display}` failed: {io}"),
        )),
        other => DesktopError::Io(std::io::Error::other(format!(
            "connecting to the X11 display `{display}` failed: {other}"
        ))),
    }
}

/// Map a transport failure to a typed desktop error.
pub(crate) fn connection_error(operation: &str, error: &ConnectionError) -> DesktopError {
    DesktopError::Io(std::io::Error::other(format!(
        "X11 {operation} failed: {error}"
    )))
}

/// Map a failed request or reply to a typed desktop error.
pub(crate) fn reply_error(operation: &str, error: &ReplyError) -> DesktopError {
    match error {
        ReplyError::X11Error(x11_error) if x11_error.error_kind == ErrorKind::Access => {
            DesktopError::PermissionDenied(format!(
                "the X server refused {operation}: {x11_error:?}"
            ))
        }
        _ => DesktopError::Io(std::io::Error::other(format!(
            "X11 {operation} failed: {error}"
        ))),
    }
}

/// Map an ID allocation failure to a typed desktop error.
pub(crate) fn id_error(operation: &str, error: &ReplyOrIdError) -> DesktopError {
    DesktopError::Io(std::io::Error::other(format!(
        "X11 {operation} failed: {error}"
    )))
}

/// Wait for the reply of `cookie`, mapping failures to typed desktop errors.
///
/// # Errors
///
/// Returns [`DesktopError`] when the request cannot be sent or the server
/// answers with an error.
pub(crate) fn reply<T, C>(
    operation: &str,
    cookie: Result<Cookie<'_, C, T>, ConnectionError>,
) -> Result<T, DesktopError>
where
    C: RequestConnection,
    T: TryParse,
{
    let cookie = cookie.map_err(|error| connection_error(operation, &error))?;
    cookie
        .reply()
        .map_err(|error| reply_error(operation, &error))
}

/// One shared X11 connection with lazy open and failure-driven reset.
#[derive(Debug)]
pub(crate) struct X11Connection {
    client: Mutex<Option<X11Client>>,
    capabilities: AtomicU8,
}

impl X11Connection {
    /// Create a handle with no open connection.
    pub(crate) fn new() -> Self {
        Self {
            client: Mutex::new(None),
            capabilities: AtomicU8::new(0),
        }
    }

    /// The process-wide shared handle.
    ///
    /// The handle is kept as a weak reference: once the driver and the
    /// accessibility backend are dropped, the connection closes and a later
    /// call opens a new one.
    pub(crate) fn shared() -> Arc<Self> {
        static SHARED: OnceLock<Mutex<Weak<X11Connection>>> = OnceLock::new();
        let slot = SHARED.get_or_init(|| Mutex::new(Weak::new()));
        let mut guard = slot.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(connection) = guard.upgrade() {
            return connection;
        }
        let connection = Arc::new(Self::new());
        *guard = Arc::downgrade(&connection);
        connection
    }

    /// Run `operation` on the shared client, opening the connection first.
    ///
    /// A [`DesktopError::Io`] result drops the cached connection so the next
    /// call reconnects; the capabilities stay empty until it does.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the connection cannot be opened or the
    /// operation fails.
    pub(crate) fn with_client<T>(
        &self,
        operation: impl FnOnce(&X11Client) -> Result<T, DesktopError>,
    ) -> Result<T, DesktopError> {
        let mut client = self.client.lock().unwrap_or_else(PoisonError::into_inner);
        if client.is_none() {
            match X11Client::connect() {
                Ok(connected) => {
                    self.capabilities
                        .store(connected.capability_bits(), Ordering::Relaxed);
                    *client = Some(connected);
                }
                Err(error) => {
                    self.capabilities.store(0, Ordering::Relaxed);
                    return Err(error);
                }
            }
        }
        let Some(session) = client.as_ref() else {
            return Err(DesktopError::Unsupported(
                "the X11 connection is not available".into(),
            ));
        };
        let result = operation(session);
        if matches!(result.as_ref(), Err(DesktopError::Io(_))) {
            *client = None;
            self.capabilities.store(0, Ordering::Relaxed);
        }
        result
    }

    /// The capabilities of the connection as last observed.
    ///
    /// Probing first keeps a fresh handle honest: with no display there are no
    /// capabilities, and after a loss the probe reconnects.
    pub(crate) fn capabilities(&self) -> Capabilities {
        if let Err(error) = self.with_client(|_client| Ok(())) {
            tracing::debug!(%error, "X11 capabilities are unavailable");
        }
        CapabilitySet::from_bits(self.capabilities.load(Ordering::Relaxed)).to_contract()
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::DesktopError;

    use super::X11Client;

    #[test]
    fn a_malformed_display_is_a_typed_error() {
        assert!(matches!(
            X11Client::connect_to(""),
            Err(DesktopError::Unsupported(_))
        ));
        assert!(matches!(
            X11Client::connect_to("not a display"),
            Err(DesktopError::Unsupported(_))
        ));
    }

    #[test]
    fn a_missing_display_is_a_typed_error() {
        if std::env::var_os("DISPLAY").is_some() {
            // Another test cannot remove DISPLAY from a shared process
            // safely, so the absent-display branch is only asserted where it
            // is actually absent; elsewhere the same typed path is covered by
            // the malformed-display case above.
            assert!(matches!(
                X11Client::connect_to(""),
                Err(DesktopError::Unsupported(_))
            ));
        } else {
            assert!(matches!(
                X11Client::connect(),
                Err(DesktopError::Unsupported(_))
            ));
        }
    }
}
