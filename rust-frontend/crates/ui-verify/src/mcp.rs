//! Development-only MCP inspection bridge.
//!
//! [`InspectionBridge`] is the app-side half of the agent loop: it installs
//! [`egui_inspection::InspectionPlugin`] on an [`egui::Context`], binds the
//! loopback endpoint configured by `[verification] mcp_port`, and speaks the
//! inspection protocol so an external `egui-mcp` server can read the AccessKit
//! tree, inject input, capture screenshots and wait for the UI to settle.
//! [`tool_names`] lists the agent-facing tools that server exposes through
//! `egui_mcp`'s router.
//!
//! The endpoint has no authentication and grants full control of the UI and of
//! its screen contents, so this module sits behind the non-default `mcp`
//! feature and is meant for development builds only.

use std::error::Error;
use std::fmt;
use std::io::{self, BufReader, BufWriter};
use std::net::{Ipv4Addr, SocketAddr, TcpListener, TcpStream};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{self, Receiver, TryRecvError};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

use egui::{Context, RawInput};
use egui_inspection::protocol::write_handshake;
use egui_inspection::{InspectionPlugin, Request, Response, read_message, write_message};
use ui_core::config::{ConfigError, VerificationConfig};

/// Label the inspection plugin reports for this app.
const APP_LABEL: &str = "phoenix-rust-frontend";

/// How long a connection waits for the UI to service one request.
const REQUEST_TIMEOUT: Duration = Duration::from_secs(20);

/// Pause between frames while a request is in flight.
///
/// Nothing else paints the bridge's context, so the connection thread runs the
/// frames itself; the pause keeps an idle wait from spinning a core.
const FRAME_PAUSE: Duration = Duration::from_millis(1);

/// Starts the inspection endpoint.
#[derive(Debug, Clone, Copy)]
pub struct InspectionBridge;

impl InspectionBridge {
    /// Binds `config.mcp_port` on loopback and starts serving the inspection protocol.
    ///
    /// Port `0` asks the operating system for an ephemeral port; [`BridgeHandle::port`]
    /// reports the port that was actually bound.
    ///
    /// # Errors
    ///
    /// Returns [`BridgeError::Bind`] when the port cannot be bound,
    /// [`BridgeError::Configuration`] when the port is not permitted for this
    /// process, and [`BridgeError::Unsupported`] when the platform cannot run
    /// the serving thread.
    pub fn start(config: &VerificationConfig) -> Result<BridgeHandle, BridgeError> {
        let port = config.mcp_port;
        let listener = TcpListener::bind((Ipv4Addr::LOCALHOST, port))
            .map_err(|source| bind_error(port, source))?;
        let address = listener
            .local_addr()
            .map_err(|source| bind_error(port, source))?;
        let context = Context::default();
        context.add_plugin(InspectionPlugin::new(Some(APP_LABEL.to_owned())));
        let running = Arc::new(AtomicBool::new(true));
        let acceptor = {
            let running = Arc::clone(&running);
            let spawned = thread::Builder::new()
                .name("ui-verify-inspection".to_owned())
                .spawn(move || accept_connections(&listener, &context, &running));
            match spawned {
                Ok(acceptor) => acceptor,
                // Threads exist on every desktop target; elsewhere the bridge
                // cannot run at all.
                Err(_) => return Err(BridgeError::Unsupported),
            }
        };
        Ok(BridgeHandle {
            address,
            running,
            acceptor: Some(acceptor),
        })
    }
}

/// Handle to a running inspection endpoint.
#[derive(Debug)]
pub struct BridgeHandle {
    /// Loopback address the endpoint is bound to.
    address: SocketAddr,
    /// Cleared by [`BridgeHandle::stop`]; the accept loop exits when it sees this.
    running: Arc<AtomicBool>,
    /// The accept thread, joined by [`BridgeHandle::stop`].
    acceptor: Option<JoinHandle<()>>,
}

impl BridgeHandle {
    /// The port the endpoint is actually bound to.
    #[must_use]
    pub fn port(&self) -> u16 {
        self.address.port()
    }

    /// Stops serving and releases the port.
    ///
    /// Connections already being served finish, or time out, on their own.
    pub fn stop(mut self) {
        self.running.store(false, Ordering::Release);
        // The accept loop only re-checks `running` after `accept` returns, so
        // wake it with one loopback connection. A refused connection means the
        // listener is already gone and the loop has exited by itself.
        if let Ok(stream) = TcpStream::connect(self.address) {
            drop(stream);
        }
        if let Some(acceptor) = self.acceptor.take()
            && let Err(panic) = acceptor.join()
        {
            // The accept thread panicked; its listener was released on unwind.
            drop(panic);
        }
    }
}

/// Names of the MCP tools `egui_mcp` serves for an attached app.
///
/// `egui_mcp` routes `egui_inspection_tools` over the inspection protocol; the
/// names are the agent-facing surface of the endpoint started by
/// [`InspectionBridge::start`].
#[must_use]
pub fn tool_names() -> Vec<String> {
    egui_mcp::UiServer::router()
        .list_all()
        .into_iter()
        .map(|tool| tool.name.to_string())
        .collect()
}

/// Accepts inspection clients until `running` is cleared.
fn accept_connections(listener: &TcpListener, context: &Context, running: &AtomicBool) {
    while running.load(Ordering::Acquire) {
        match listener.accept() {
            Ok((stream, _peer)) => {
                if !running.load(Ordering::Acquire) {
                    // The stop wake-up connection; the listener is about to close.
                    break;
                }
                spawn_connection(stream, context);
            }
            Err(error) if error.kind() == io::ErrorKind::Interrupted => {}
            Err(_error) => {
                // The listener itself failed; it cannot accept again and there
                // is no caller left to report it to.
                break;
            }
        }
    }
}

/// Serves one client on its own thread.
fn spawn_connection(stream: TcpStream, context: &Context) {
    let context = context.clone();
    let spawned = thread::Builder::new()
        .name("ui-verify-inspection-connection".to_owned())
        .spawn(move || serve_connection(stream, &context));
    if let Ok(handle) = spawned {
        // Detached: the connection ends with its client, not with the listener.
        drop(handle);
    }
}

/// Speaks the inspection protocol on one connection until the client leaves.
fn serve_connection(stream: TcpStream, context: &Context) -> io::Result<()> {
    let mut reader = BufReader::new(stream.try_clone()?);
    let mut writer = BufWriter::new(stream);
    write_handshake(&mut writer)?;
    loop {
        let request: Request = read_message(&mut reader)?;
        let response = service(context, request);
        write_message(&mut writer, &response)?;
    }
}

/// Runs one request on the context and returns its response.
fn service(context: &Context, request: Request) -> Response {
    let (sender, receiver) = mpsc::channel();
    let submitted = context.with_plugin::<InspectionPlugin, _>(|plugin| {
        plugin.submit(request, move |response| {
            // A timed-out request has dropped its receiver; the late reply is
            // then simply discarded.
            drop(sender.send(response));
        });
    });
    if submitted.is_none() {
        return Response::Error {
            message: "the inspection plugin is not registered on the context".to_owned(),
        };
    }
    drive_until_reply(context, &receiver)
}

/// Runs frames until the plugin replies or the request times out.
fn drive_until_reply(context: &Context, receiver: &Receiver<Response>) -> Response {
    let deadline = Instant::now() + REQUEST_TIMEOUT;
    loop {
        let output = context.run_ui(RawInput::default(), |_ui| {});
        output.drop_without_applying_deltas();
        match receiver.try_recv() {
            Ok(response) => return response,
            Err(TryRecvError::Empty) => {}
            Err(TryRecvError::Disconnected) => {
                return Response::Error {
                    message: "the inspection request was dropped before it replied".to_owned(),
                };
            }
        }
        if Instant::now() >= deadline {
            return Response::Error {
                message: format!(
                    "no reply within {REQUEST_TIMEOUT:?}; the app may not be able to paint"
                ),
            };
        }
        thread::sleep(FRAME_PAUSE);
    }
}

/// Maps a listener failure to the bridge error that explains it.
fn bind_error(port: u16, source: io::Error) -> BridgeError {
    if source.kind() == io::ErrorKind::PermissionDenied {
        BridgeError::Configuration {
            field: "verification.mcp_port".to_owned(),
            message: format!("port {port} is not permitted for this process: {source}"),
        }
    } else {
        BridgeError::Bind { port, source }
    }
}

/// Errors produced while starting the inspection bridge.
#[derive(Debug)]
pub enum BridgeError {
    /// The inspection port could not be bound.
    Bind {
        /// Port that was requested.
        port: u16,
        /// Underlying socket error.
        source: io::Error,
    },
    /// The platform cannot run the inspection bridge.
    Unsupported,
    /// The verification configuration is not usable.
    Configuration {
        /// Dotted configuration field, or the configuration source path.
        field: String,
        /// Why the value is unusable.
        message: String,
    },
}

impl fmt::Display for BridgeError {
    fn fmt(&self, formatter: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Bind { port, source } => {
                write!(formatter, "could not bind inspection port {port}: {source}")
            }
            Self::Unsupported => {
                formatter.write_str("the inspection bridge is not supported on this platform")
            }
            Self::Configuration { field, message } => {
                write!(formatter, "invalid configuration `{field}`: {message}")
            }
        }
    }
}

impl Error for BridgeError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            Self::Bind { source, .. } => Some(source),
            Self::Unsupported | Self::Configuration { .. } => None,
        }
    }
}

impl From<ConfigError> for BridgeError {
    fn from(source: ConfigError) -> Self {
        match source {
            ConfigError::Validation { field, message } => Self::Configuration { field, message },
            ConfigError::Read { path, source } => Self::Configuration {
                field: path.display().to_string(),
                message: source.to_string(),
            },
            ConfigError::Parse { path, source } => Self::Configuration {
                field: path.display().to_string(),
                message: source.to_string(),
            },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_permission_denied_port_is_a_configuration_error() {
        let error = bind_error(80, io::Error::from(io::ErrorKind::PermissionDenied));
        assert!(matches!(
            error,
            BridgeError::Configuration { ref field, .. } if field == "verification.mcp_port"
        ));
    }

    #[test]
    fn an_address_in_use_is_a_bind_error() {
        let error = bind_error(5719, io::Error::from(io::ErrorKind::AddrInUse));
        assert!(matches!(error, BridgeError::Bind { port: 5719, .. }));
    }
}
