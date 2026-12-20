//! Held key and button tracking for the X11 input path.
//!
//! Every successful press is recorded so a stop or a driver shutdown can
//! release the input in reverse press order. This module is display
//! independent and tested on every host.

use phoenix_desktop_types::{DesktopError, MouseButton, Primitive};

/// One key or button currently held down by the driver.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Held {
    /// A named key.
    Key(String),
    /// A mouse button.
    Button(MouseButton),
}

impl Held {
    /// The primitive that releases this item.
    #[must_use]
    pub(crate) fn release_primitive(&self) -> Primitive {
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
pub(crate) trait PrimitiveSink {
    /// Send one primitive to the operating system.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] when the platform refuses the primitive.
    fn send(&mut self, primitive: &Primitive) -> Result<(), DesktopError>;
}

/// Tracks held keys and buttons so they can be released in reverse order.
#[derive(Debug, Default)]
pub(crate) struct HeldInputs {
    items: Vec<Held>,
}

impl HeldInputs {
    /// Send `primitive`, recording presses and forgetting successful releases.
    ///
    /// # Errors
    ///
    /// Returns [`DesktopError`] from the sink; a failed press is not recorded.
    pub(crate) fn perform<S: PrimitiveSink>(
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
    ///
    /// # Errors
    ///
    /// Returns the first [`DesktopError`] from the sink, if any release failed.
    pub(crate) fn release_all<S: PrimitiveSink>(
        &mut self,
        sink: &mut S,
    ) -> Result<(), DesktopError> {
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

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::{DesktopError, MouseButton, Primitive};

    use super::{HeldInputs, PrimitiveSink};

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
}
