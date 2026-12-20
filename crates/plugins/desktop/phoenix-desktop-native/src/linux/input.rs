//! Synthetic input over XTEST.
//!
//! XTEST injects events as if the core input devices produced them. When the
//! extension is unavailable every injection returns
//! [`DesktopError::Unsupported`]; no primitive is silently dropped.
//!
//! The input-event stream reports a lost listener: without an `XRecord` or XI2
//! subscription this backend cannot prove who produced an event, so takeover
//! and stop decisions must fail closed.

use std::sync::{Mutex, PoisonError};

use phoenix_desktop_types::{DesktopError, InputSignal, MouseButton, Primitive};
use tokio::sync::mpsc;
use x11rb::connection::Connection;
use x11rb::protocol::xproto::{self, ConnectionExt as XprotoExt, KeyButMask};
use x11rb::protocol::xtest::ConnectionExt as XtestExt;

use super::capture;
use super::connection::{connection_error, reply_error, X11Client, X11Connection};
use super::held::{HeldInputs, PrimitiveSink};
use super::keyboard::{self, KeyMap};

/// Maximum number of characters one text primitive types.
pub(crate) const MAX_TEXT_CHARS: usize = 4096;

/// Maximum number of wheel notches one primitive scrolls.
pub(crate) const MAX_WHEEL_NOTCHES: u32 = 100;

/// X11 wheel button that scrolls up.
const WHEEL_UP_BUTTON: u8 = 4;

/// X11 wheel button that scrolls down.
const WHEEL_DOWN_BUTTON: u8 = 5;

/// The X11 button numbers of the contract mouse buttons.
fn button_number(button: MouseButton) -> u8 {
    match button {
        MouseButton::Left => 1,
        MouseButton::Middle => 2,
        MouseButton::Right => 3,
    }
}

/// Sends primitives through XTEST on the shared connection.
pub(crate) struct XtestSink<'a> {
    connection: &'a X11Connection,
}

impl<'a> XtestSink<'a> {
    /// Create a sink that injects through `connection`.
    pub(crate) fn new(connection: &'a X11Connection) -> Self {
        Self { connection }
    }
}

impl PrimitiveSink for XtestSink<'_> {
    fn send(&mut self, primitive: &Primitive) -> Result<(), DesktopError> {
        match primitive {
            Primitive::PointerMove { x, y } => self
                .connection
                .with_client(|client| pointer_move(client, *x, *y)),
            Primitive::Button { button, pressed } => self
                .connection
                .with_client(|client| send_button(client, *button, *pressed)),
            Primitive::Wheel { delta } => {
                self.connection.with_client(|client| wheel(client, *delta))
            }
            Primitive::Key { name, pressed } => self
                .connection
                .with_client(|client| key(client, name, *pressed)),
            Primitive::Text { text } => self
                .connection
                .with_client(|client| type_text(client, text)),
        }
    }
}

/// Execute one primitive, tracking held keys and buttons for release.
///
/// # Errors
///
/// Returns [`DesktopError`] when the server refuses the primitive.
pub(crate) fn perform(
    connection: &X11Connection,
    held: &Mutex<HeldInputs>,
    primitive: Primitive,
) -> Result<(), DesktopError> {
    let mut held = held.lock().unwrap_or_else(PoisonError::into_inner);
    held.perform(&mut XtestSink::new(connection), primitive)
}

/// Subscribe to the system-wide input stream.
///
/// The stream reports [`InputSignal::ListenerLost`] immediately because no
/// `XRecord` or XI2 listener exists in this build; no events follow.
pub(crate) fn input_events() -> mpsc::Receiver<InputSignal> {
    crate::events::lost_listener(
        "the X11 input listener (XRecord or XI2) is not implemented in this build",
    )
}

/// Inject one XTEST event and surface the server's answer.
fn fake_input(
    client: &X11Client,
    event: u8,
    detail: u8,
    x: i16,
    y: i16,
) -> Result<(), DesktopError> {
    if !client.extensions().xtest {
        return Err(DesktopError::Unsupported(
            "synthetic input needs the XTEST extension, which this X server does not provide"
                .into(),
        ));
    }
    client
        .connection()
        .xtest_fake_input(event, detail, x11rb::CURRENT_TIME, client.root(), x, y, 0)
        .map_err(|error| connection_error("XTEST input", &error))?
        .check()
        .map_err(|error| reply_error("XTEST input", &error))
}

/// Move the pointer to absolute root coordinates.
fn pointer_move(client: &X11Client, x: i32, y: i32) -> Result<(), DesktopError> {
    let x = i16::try_from(x).map_err(|_| {
        DesktopError::InvalidInput(format!("pointer x {x} is outside the X11 coordinate range"))
    })?;
    let y = i16::try_from(y).map_err(|_| {
        DesktopError::InvalidInput(format!("pointer y {y} is outside the X11 coordinate range"))
    })?;
    fake_input(client, xproto::MOTION_NOTIFY_EVENT, 0, x, y)
}

/// Press or release one mouse button.
fn send_button(client: &X11Client, button: MouseButton, pressed: bool) -> Result<(), DesktopError> {
    let event = if pressed {
        xproto::BUTTON_PRESS_EVENT
    } else {
        xproto::BUTTON_RELEASE_EVENT
    };
    fake_input(client, event, button_number(button), 0, 0)
}

/// Scroll by whole wheel notches; positive deltas scroll down.
fn wheel(client: &X11Client, delta: i32) -> Result<(), DesktopError> {
    let notches = delta.unsigned_abs();
    if notches > MAX_WHEEL_NOTCHES {
        return Err(DesktopError::InvalidInput(format!(
            "wheel delta {delta} exceeds the {MAX_WHEEL_NOTCHES}-notch bound of one primitive"
        )));
    }
    let wheel_button = if delta >= 0 {
        WHEEL_DOWN_BUTTON
    } else {
        WHEEL_UP_BUTTON
    };
    for _ in 0..notches {
        fake_input(client, xproto::BUTTON_PRESS_EVENT, wheel_button, 0, 0)?;
        fake_input(client, xproto::BUTTON_RELEASE_EVENT, wheel_button, 0, 0)?;
    }
    Ok(())
}

/// Press or release a named key.
fn key(client: &X11Client, name: &str, pressed: bool) -> Result<(), DesktopError> {
    let symbol = keyboard::key_symbol(name)
        .ok_or_else(|| DesktopError::InvalidInput(format!("unknown key `{name}`")))?;
    let map = keyboard_map(client)?;
    let (keycode, shift) = map.lookup(symbol).ok_or_else(|| {
        DesktopError::InvalidInput(format!(
            "key `{name}` is not mapped by the current keyboard layout"
        ))
    })?;
    let modifier = if shift { map.shift_keycode() } else { None };
    inject(client, keycode, modifier, pressed)
}

/// Press or release a key, holding a modifier around the event when needed.
fn inject(
    client: &X11Client,
    keycode: u8,
    modifier: Option<u8>,
    pressed: bool,
) -> Result<(), DesktopError> {
    let event = if pressed {
        xproto::KEY_PRESS_EVENT
    } else {
        xproto::KEY_RELEASE_EVENT
    };
    let Some(modifier) = modifier else {
        return fake_input(client, event, keycode, 0, 0);
    };
    fake_input(client, xproto::KEY_PRESS_EVENT, modifier, 0, 0)?;
    let result = fake_input(client, event, keycode, 0, 0);
    let released = fake_input(client, xproto::KEY_RELEASE_EVENT, modifier, 0, 0);
    result?;
    released
}

/// Press and release one key.
fn tap(client: &X11Client, keycode: u8) -> Result<(), DesktopError> {
    fake_input(client, xproto::KEY_PRESS_EVENT, keycode, 0, 0)?;
    fake_input(client, xproto::KEY_RELEASE_EVENT, keycode, 0, 0)
}

/// Press and release a key while optionally holding a modifier.
fn tap_with_modifier(
    client: &X11Client,
    keycode: u8,
    modifier: Option<u8>,
) -> Result<(), DesktopError> {
    let Some(modifier) = modifier else {
        return tap(client, keycode);
    };
    fake_input(client, xproto::KEY_PRESS_EVENT, modifier, 0, 0)?;
    let result = tap(client, keycode);
    let released = fake_input(client, xproto::KEY_RELEASE_EVENT, modifier, 0, 0);
    result?;
    released
}

/// Type bounded Latin-1 text through the current keyboard layout.
///
/// Every character is resolved before the first event is injected, so an
/// unsupported character types nothing. A server failure during injection can
/// still leave a prefix typed; the error names the failure.
fn type_text(client: &X11Client, text: &str) -> Result<(), DesktopError> {
    let characters = text.chars().count();
    if characters == 0 {
        return Err(DesktopError::InvalidInput("the text is empty".into()));
    }
    if characters > MAX_TEXT_CHARS {
        return Err(DesktopError::InvalidInput(format!(
            "the text has {characters} characters; at most {MAX_TEXT_CHARS} are typed per primitive"
        )));
    }
    let map = keyboard_map(client)?;
    let caps_lock = caps_lock(client)?;
    let shift_keycode = map.shift_keycode();
    let mut plan = Vec::with_capacity(characters);
    for character in text.chars() {
        let symbol = keyboard::text_symbol(character).ok_or_else(|| {
            DesktopError::InvalidInput(format!(
                "character `{character}` cannot be typed: text input covers Latin-1 only"
            ))
        })?;
        let (keycode, shift) = map.lookup(symbol).ok_or_else(|| {
            DesktopError::InvalidInput(format!(
                "character `{character}` is not mapped by the current keyboard layout"
            ))
        })?;
        // Caps Lock inverts the shift level of letters.
        let shift = if character.is_alphabetic() {
            shift ^ caps_lock
        } else {
            shift
        };
        let modifier = if shift { shift_keycode } else { None };
        plan.push((keycode, modifier));
    }
    for (keycode, modifier) in plan {
        tap_with_modifier(client, keycode, modifier)?;
    }
    Ok(())
}

/// Read the keyboard mapping of the server.
fn keyboard_map(client: &X11Client) -> Result<KeyMap, DesktopError> {
    let setup = client.connection().setup();
    let first = setup.min_keycode;
    let count = u16::from(setup.max_keycode)
        .saturating_sub(u16::from(setup.min_keycode))
        .saturating_add(1);
    let count = u8::try_from(count).map_err(|_| {
        DesktopError::Unsupported("the keyboard mapping does not fit one X11 request".into())
    })?;
    let reply = client
        .connection()
        .get_keyboard_mapping(first, count)
        .map_err(|error| connection_error("keyboard mapping", &error))?
        .reply()
        .map_err(|error| reply_error("keyboard mapping", &error))?;
    Ok(KeyMap::new(
        first,
        reply.keysyms_per_keycode,
        &reply.keysyms,
    ))
}

/// True when Caps Lock is currently locked.
fn caps_lock(client: &X11Client) -> Result<bool, DesktopError> {
    let pointer = capture::query_pointer(client)?;
    Ok(pointer.mask.contains(KeyButMask::LOCK))
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{InputSignal, MouseButton};

    use super::{button_number, input_events};

    #[test]
    fn contract_buttons_map_to_x11_button_numbers() {
        assert_eq!(button_number(MouseButton::Left), 1);
        assert_eq!(button_number(MouseButton::Middle), 2);
        assert_eq!(button_number(MouseButton::Right), 3);
    }

    #[tokio::test]
    async fn the_input_stream_reports_the_listener_as_lost() {
        let mut stream = input_events();
        assert!(matches!(
            stream.recv().await,
            Some(InputSignal::ListenerLost { reason }) if reason.contains("XRecord")
        ));
        assert!(stream.recv().await.is_none());
    }
}
