//! Synthetic input: `enigo` primitives and held key/button tracking.

use std::sync::{Mutex, PoisonError};

use enigo::{Axis, Button, Coordinate, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use phoenix_desktop_types::{DesktopError, MouseButton, Primitive};

/// Serializes tests that move the one physical pointer.
///
/// The pointer is shared process-external state: a test that moves it while
/// another test asserts on it makes both results meaningless, so the realtime
/// tests hold this lock for every pointer transaction.
#[cfg(test)]
pub(crate) static POINTER_LOCK: Mutex<()> = Mutex::new(());

/// Base added to the process id so our injection tag never collides with the
/// small marker values other automation software puts in `dwExtraInfo`.
const SESSION_TAG_BASE: usize = 0x0DE0_5000;

/// The tag written to `dwExtraInfo` on every event this driver injects.
///
/// The tag identifies events produced by this Phoenix process; a low-level
/// hook can then tell our own input from another program's injected input.
pub(crate) fn session_tag() -> usize {
    match usize::try_from(std::process::id()) {
        Ok(process) => process.saturating_add(SESSION_TAG_BASE),
        // A process id wider than `usize` cannot exist on the targets Phoenix
        // builds for; the bare base keeps the tag in its reserved range.
        Err(_) => SESSION_TAG_BASE,
    }
}

/// The `enigo` settings used for every injected event.
fn input_settings() -> Settings {
    Settings {
        windows_dw_extra_info: Some(session_tag()),
        ..Settings::default()
    }
}

/// Turn an `enigo` failure into a typed desktop error.
fn input_error(operation: &str, error: &enigo::InputError) -> DesktopError {
    DesktopError::Io(std::io::Error::other(format!(
        "{operation} failed: {error}"
    )))
}

/// Map a contract mouse button to the `enigo` button.
fn button_of(button: MouseButton) -> Button {
    match button {
        MouseButton::Left => Button::Left,
        MouseButton::Right => Button::Right,
        MouseButton::Middle => Button::Middle,
    }
}

/// Map a press flag to the `enigo` direction.
fn direction(pressed: bool) -> Direction {
    if pressed {
        Direction::Press
    } else {
        Direction::Release
    }
}

/// Resolve a contract key name to an `enigo` key.
///
/// Names are case-insensitive: modifiers (`ctrl`, `shift`, `alt`, `meta` and
/// their aliases), editing keys (`enter`, `tab`, `escape`, `space`,
/// `backspace`, `delete`), navigation keys (`up`, `down`, `left`, `right`,
/// `home`, `end`, `pageup`, `pagedown`, `insert`) and `f1` through `f12`.
/// Any other single character is typed through [`Key::Unicode`].
///
/// # Errors
///
/// Returns [`DesktopError::InvalidInput`] when the name is empty, has more
/// than one character, or is not a known key.
fn key_from_name(name: &str) -> Result<Key, DesktopError> {
    let normalized = name.trim().to_ascii_lowercase();
    let key = match normalized.as_str() {
        "ctrl" | "control" => Key::Control,
        "shift" => Key::Shift,
        "alt" | "option" => Key::Alt,
        "meta" | "win" | "super" | "cmd" | "command" => Key::Meta,
        "enter" | "return" => Key::Return,
        "tab" => Key::Tab,
        "escape" | "esc" => Key::Escape,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" | "del" => Key::Delete,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" | "page_up" => Key::PageUp,
        "pagedown" | "page_down" => Key::PageDown,
        "insert" | "ins" => Key::Insert,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        _ => {
            let mut characters = normalized.chars();
            match (characters.next(), characters.next()) {
                (Some(character), None) => Key::Unicode(character),
                _ => return Err(DesktopError::InvalidInput(format!("unknown key `{name}`"))),
            }
        }
    };
    Ok(key)
}

/// One key or button currently held down by the driver.
#[derive(Debug, Clone, PartialEq, Eq)]
enum Held {
    /// A named key.
    Key(String),
    /// A mouse button.
    Button(MouseButton),
}

impl Held {
    /// The primitive that releases this item.
    fn release_primitive(&self) -> Primitive {
        match self {
            Self::Key(name) => Primitive::Key {
                name: name.clone(),
                pressed: false,
            },
            Self::Button(button) => Primitive::Button {
                button: *button,
                pressed: false,
            },
        }
    }
}

/// A destination for input primitives.
trait PrimitiveSink {
    /// Send one primitive to the operating system.
    fn send(&mut self, primitive: &Primitive) -> Result<(), DesktopError>;
}

/// Tracks held keys and buttons so they can be released in reverse order.
#[derive(Debug, Default)]
struct HeldInputs {
    items: Vec<Held>,
}

impl HeldInputs {
    /// Send `primitive`, recording presses and forgetting successful releases.
    fn perform<S: PrimitiveSink>(
        &mut self,
        sink: &mut S,
        primitive: Primitive,
    ) -> Result<(), DesktopError> {
        sink.send(&primitive)?;
        match primitive {
            Primitive::Key {
                name,
                pressed: true,
            } => self.items.push(Held::Key(name)),
            Primitive::Key {
                name,
                pressed: false,
            } => self.release(&Held::Key(name)),
            Primitive::Button {
                button,
                pressed: true,
            } => self.items.push(Held::Button(button)),
            Primitive::Button {
                button,
                pressed: false,
            } => self.release(&Held::Button(button)),
            _ => {}
        }
        Ok(())
    }

    /// Release everything held, newest first.
    ///
    /// An item whose release fails stays tracked so a later attempt can retry
    /// it; the first failure is returned after every remaining item has been
    /// attempted.
    fn release_all<S: PrimitiveSink>(&mut self, sink: &mut S) -> Result<(), DesktopError> {
        let held = std::mem::take(&mut self.items);
        let mut failed = Vec::new();
        let mut first_error = None;
        for item in held.into_iter().rev() {
            match sink.send(&item.release_primitive()) {
                Ok(()) => {}
                Err(error) => {
                    if first_error.is_none() {
                        first_error = Some(error);
                    }
                    failed.push(item);
                }
            }
        }
        failed.reverse();
        self.items = failed;
        match first_error {
            Some(error) => Err(error),
            None => Ok(()),
        }
    }

    /// Forget the newest matching held item, if any.
    fn release(&mut self, item: &Held) {
        if let Some(position) = self.items.iter().rposition(|held| held == item) {
            self.items.remove(position);
        }
    }
}

/// The lazy synthetic-input state owned by the driver.
#[derive(Debug)]
pub(crate) struct HeldState {
    enigo: Enigo,
    held: HeldInputs,
}

impl Drop for HeldState {
    fn drop(&mut self) {
        let mut sink = EnigoSink {
            enigo: &mut self.enigo,
        };
        if let Err(error) = self.held.release_all(&mut sink) {
            tracing::warn!(%error, "held inputs could not all be released while shutting down");
        }
    }
}

/// Sends primitives through `enigo`.
struct EnigoSink<'a> {
    enigo: &'a mut Enigo,
}

impl PrimitiveSink for EnigoSink<'_> {
    fn send(&mut self, primitive: &Primitive) -> Result<(), DesktopError> {
        match primitive {
            Primitive::PointerMove { x, y } => self
                .enigo
                .move_mouse(*x, *y, Coordinate::Abs)
                .map_err(|error| input_error("pointer move", &error)),
            Primitive::Button { button, pressed } => self
                .enigo
                .button(button_of(*button), direction(*pressed))
                .map_err(|error| input_error("mouse button", &error)),
            Primitive::Wheel { delta } => self
                .enigo
                .scroll(*delta, Axis::Vertical)
                .map_err(|error| input_error("wheel scroll", &error)),
            Primitive::Key { name, pressed } => {
                let key = key_from_name(name)?;
                self.enigo
                    .key(key, direction(*pressed))
                    .map_err(|error| input_error("key", &error))
            }
            Primitive::Text { text } => self
                .enigo
                .text(text)
                .map_err(|error| input_error("text entry", &error)),
        }
    }
}

/// Run `operation` against the lazily created input state.
fn with_state<T>(
    state: &Mutex<Option<HeldState>>,
    operation: impl FnOnce(&mut HeldState) -> Result<T, DesktopError>,
) -> Result<T, DesktopError> {
    let mut guard = state.lock().unwrap_or_else(PoisonError::into_inner);
    if guard.is_none() {
        let enigo = Enigo::new(&input_settings()).map_err(|error| {
            DesktopError::Unsupported(format!(
                "the synthetic-input backend is unavailable: {error}"
            ))
        })?;
        *guard = Some(HeldState {
            enigo,
            held: HeldInputs::default(),
        });
    }
    match guard.as_mut() {
        Some(input) => operation(input),
        None => Err(DesktopError::Unsupported(
            "the synthetic-input backend is unavailable".into(),
        )),
    }
}

/// Execute one primitive through the synthetic-input backend.
///
/// # Errors
///
/// Returns [`DesktopError`] when the backend cannot be created or `enigo`
/// refuses the primitive.
pub(crate) fn perform(
    state: &Mutex<Option<HeldState>>,
    primitive: Primitive,
) -> Result<(), DesktopError> {
    with_state(state, |input| {
        let mut sink = EnigoSink {
            enigo: &mut input.enigo,
        };
        input.held.perform(&mut sink, primitive)
    })
}

#[cfg(test)]
mod tests {
    use std::sync::{Mutex, PoisonError};

    use enigo::Mouse;
    use phoenix_desktop_types::{DesktopError, MouseButton, Primitive};

    use super::{
        key_from_name, perform, session_tag, with_state, HeldInputs, PrimitiveSink, POINTER_LOCK,
    };

    /// Records primitives and can refuse one scripted primitive.
    #[derive(Default)]
    struct FakeSink {
        sent: Vec<Primitive>,
        fail_on: Option<Primitive>,
    }

    impl PrimitiveSink for FakeSink {
        fn send(&mut self, primitive: &Primitive) -> Result<(), DesktopError> {
            if self.fail_on.as_ref() == Some(primitive) {
                return Err(DesktopError::Io(std::io::Error::other(
                    "the fake refused the primitive",
                )));
            }
            self.sent.push(primitive.clone());
            Ok(())
        }
    }

    #[test]
    fn release_all_unwinds_in_reverse_press_order() -> Result<(), DesktopError> {
        let mut held = HeldInputs::default();
        let mut sink = FakeSink::default();
        held.perform(
            &mut sink,
            Primitive::Key {
                name: "control".into(),
                pressed: true,
            },
        )?;
        held.perform(
            &mut sink,
            Primitive::Button {
                button: MouseButton::Left,
                pressed: true,
            },
        )?;
        held.release_all(&mut sink)?;
        assert!(matches!(held.items.as_slice(), []));
        let released = sink.sent.iter().rev().take(2).cloned().collect::<Vec<_>>();
        assert_eq!(
            released,
            vec![
                Primitive::Key {
                    name: "control".into(),
                    pressed: false
                },
                Primitive::Button {
                    button: MouseButton::Left,
                    pressed: false
                },
            ]
        );
        Ok(())
    }

    #[test]
    fn a_failed_release_keeps_the_item_tracked_for_a_retry() -> Result<(), DesktopError> {
        let mut held = HeldInputs::default();
        let mut sink = FakeSink::default();
        held.perform(
            &mut sink,
            Primitive::Button {
                button: MouseButton::Right,
                pressed: true,
            },
        )?;
        sink.fail_on = Some(Primitive::Button {
            button: MouseButton::Right,
            pressed: false,
        });
        assert!(held.release_all(&mut sink).is_err());
        assert_eq!(held.items.len(), 1);
        sink.fail_on = None;
        held.release_all(&mut sink)?;
        assert!(matches!(held.items.as_slice(), []));
        Ok(())
    }

    #[test]
    fn a_failed_press_is_not_tracked() {
        let mut held = HeldInputs::default();
        let mut sink = FakeSink {
            fail_on: Some(Primitive::Key {
                name: "alt".into(),
                pressed: true,
            }),
            ..FakeSink::default()
        };
        assert!(held
            .perform(
                &mut sink,
                Primitive::Key {
                    name: "alt".into(),
                    pressed: true,
                },
            )
            .is_err());
        assert!(matches!(held.items.as_slice(), []));
    }

    #[test]
    fn releasing_an_unheld_key_is_sent_without_being_tracked() -> Result<(), DesktopError> {
        let mut held = HeldInputs::default();
        let mut sink = FakeSink::default();
        held.perform(
            &mut sink,
            Primitive::Key {
                name: "shift".into(),
                pressed: false,
            },
        )?;
        assert_eq!(
            sink.sent,
            vec![Primitive::Key {
                name: "shift".into(),
                pressed: false
            }]
        );
        assert!(matches!(held.items.as_slice(), []));
        Ok(())
    }

    #[test]
    fn key_names_map_to_their_keys_and_unknown_names_are_refused() -> Result<(), DesktopError> {
        assert_eq!(key_from_name("CTRL")?, enigo::Key::Control);
        assert_eq!(key_from_name("Enter")?, enigo::Key::Return);
        assert_eq!(key_from_name("f12")?, enigo::Key::F12);
        assert_eq!(key_from_name("a")?, enigo::Key::Unicode('a'));
        assert!(matches!(
            key_from_name("not-a-key"),
            Err(DesktopError::InvalidInput(_))
        ));
        assert!(matches!(
            key_from_name(""),
            Err(DesktopError::InvalidInput(_))
        ));
        Ok(())
    }

    #[test]
    fn the_session_tag_is_not_zero() {
        assert_ne!(session_tag(), 0);
    }

    #[test]
    fn the_real_backend_moves_the_pointer_to_its_current_position() -> Result<(), DesktopError> {
        let _guard = POINTER_LOCK.lock().unwrap_or_else(PoisonError::into_inner);
        let state = Mutex::new(None);
        let read = |state: &Mutex<_>| {
            with_state(state, |input| {
                input
                    .enigo
                    .location()
                    .map_err(|error| super::input_error("pointer location", &error))
            })
        };
        let before = read(&state)?;
        perform(
            &state,
            Primitive::PointerMove {
                x: before.0,
                y: before.1,
            },
        )?;
        let after = read(&state)?;
        // The OS may round the absolute coordinate (DPI virtualisation) and a
        // person can move the physical pointer between the two reads, so the
        // delivered position is asserted to be the requested one within a
        // couple of pixels instead of exactly.
        let dx = i64::from(after.0) - i64::from(before.0);
        let dy = i64::from(after.1) - i64::from(before.1);
        assert!(
            dx.abs() <= 2 && dy.abs() <= 2,
            "moved to {after:?} instead of {before:?}"
        );
        Ok(())
    }
}
