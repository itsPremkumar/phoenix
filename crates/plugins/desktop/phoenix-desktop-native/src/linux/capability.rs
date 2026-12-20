//! Capability composition for the driver contract.
//!
//! [`phoenix_desktop_types::Capabilities`] is a bit set; this module keeps the
//! real set internally and maps it exactly with [`Capabilities::union`].

use phoenix_desktop_types::Capabilities;

/// Bit for screen capture.
pub(crate) const CAPTURE: u8 = 0b0001;
/// Bit for synthetic input.
pub(crate) const INPUT: u8 = 0b0010;
/// Bit for a native HUD.
pub(crate) const HUD: u8 = 0b0100;
/// Bit for accessibility-tree queries.
pub(crate) const ACCESSIBILITY: u8 = 0b1000;

/// Every flag this module knows.
const ALL_FLAGS: u8 = CAPTURE | INPUT | HUD | ACCESSIBILITY;

/// A set of capability flags.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CapabilitySet(u8);

impl CapabilitySet {
    /// No capabilities.
    pub(crate) const NONE: Self = Self(0);

    /// The flags as raw bits.
    #[must_use]
    pub(crate) const fn bits(self) -> u8 {
        self.0
    }

    /// Build a set from raw bits, ignoring unknown flags.
    #[must_use]
    pub(crate) const fn from_bits(bits: u8) -> Self {
        Self(bits & ALL_FLAGS)
    }

    /// Add or remove one flag.
    #[must_use]
    pub(crate) const fn with(self, flag: u8, present: bool) -> Self {
        if present {
            Self(self.0 | (flag & ALL_FLAGS))
        } else {
            Self(self.0 & !(flag & ALL_FLAGS))
        }
    }

    /// The exact contract value for this set.
    #[must_use]
    pub(crate) const fn to_contract(self) -> Capabilities {
        let mut capabilities = Capabilities::NONE;
        if self.0 & CAPTURE != 0 {
            capabilities = capabilities.union(Capabilities::CAPTURE);
        }
        if self.0 & INPUT != 0 {
            capabilities = capabilities.union(Capabilities::INPUT);
        }
        if self.0 & HUD != 0 {
            capabilities = capabilities.union(Capabilities::HUD);
        }
        if self.0 & ACCESSIBILITY != 0 {
            capabilities = capabilities.union(Capabilities::ACCESSIBILITY);
        }
        capabilities
    }
}

#[cfg(test)]
mod tests {
    use phoenix_desktop_types::Capabilities;

    use super::{CapabilitySet, ACCESSIBILITY, CAPTURE, HUD, INPUT};

    /// True when every bit of `flag` is in `set`.
    fn has(set: CapabilitySet, flag: u8) -> bool {
        set.bits() & flag == flag
    }

    #[test]
    fn an_empty_set_has_no_capabilities() {
        let empty = CapabilitySet::NONE;
        assert_eq!(empty.bits(), 0);
        assert_eq!(empty.to_contract(), Capabilities::NONE);
        assert!(!has(empty, CAPTURE));
    }

    #[test]
    fn a_single_flag_maps_to_its_own_constant() {
        for (flag, expected) in [
            (CAPTURE, Capabilities::CAPTURE),
            (INPUT, Capabilities::INPUT),
            (HUD, Capabilities::HUD),
            (ACCESSIBILITY, Capabilities::ACCESSIBILITY),
        ] {
            let set = CapabilitySet::NONE.with(flag, true);
            assert!(has(set, flag));
            assert_eq!(set.to_contract(), expected);
        }
    }

    #[test]
    fn a_combination_maps_to_exactly_its_flags() {
        let capture_and_input = CapabilitySet::NONE.with(CAPTURE, true).with(INPUT, true);
        let mapped = capture_and_input.to_contract();
        assert!(mapped.capture());
        assert!(mapped.input());
        assert!(!mapped.hud());
        assert!(!mapped.accessibility());
    }

    #[test]
    fn removing_a_flag_clears_only_that_bit() {
        let set = CapabilitySet::from_bits(0b1111).with(INPUT, false);
        assert_eq!(set.bits(), 0b1101);
        assert!(!has(set, INPUT));
        assert!(has(set, CAPTURE));
    }

    #[test]
    fn unknown_bits_are_ignored() {
        assert_eq!(CapabilitySet::from_bits(0xff).bits(), 0b1111);
    }
}
