// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-terminal-workspace\src\color_support.rs
// original inline module name: tests

    use super::*;

    #[test]
    fn test_pure_black() {
        let idx = rgb_to_xterm256(0, 0, 0);
        assert_eq!(idx, 16); // cube index 0,0,0
    }

    #[test]
    fn test_pure_white() {
        let idx = rgb_to_xterm256(255, 255, 255);
        assert_eq!(idx, 231); // cube index 5,5,5
    }

    #[test]
    fn test_mid_gray() {
        let idx = rgb_to_xterm256(128, 128, 128);
        // Should pick grayscale 243 (value 128) or nearby
        assert!(
            (232..=255).contains(&u16::from(idx)),
            "Expected grayscale, got {}",
            idx
        );
    }

    #[test]
    fn test_dim_gray() {
        let idx = rgb_to_xterm256(80, 80, 80);
        assert!(
            (232..=255).contains(&u16::from(idx)),
            "Expected grayscale for dim, got {}",
            idx
        );
    }

    #[test]
    fn test_red() {
        let idx = rgb_to_xterm256(255, 0, 0);
        assert_eq!(idx, 196); // cube 5,0,0
    }

    #[test]
    fn test_green() {
        let idx = rgb_to_xterm256(0, 255, 0);
        assert_eq!(idx, 46); // cube 0,5,0
    }

    #[test]
    fn test_blue() {
        let idx = rgb_to_xterm256(0, 0, 255);
        assert_eq!(idx, 21); // cube 0,0,5
    }

    #[test]
    fn test_rgb_truecolor() {
        // When we have truecolor, rgb() should return Color::Rgb
        // (can't easily test since it depends on env, but test the mapper)
        let color = Color::Indexed(rgb_to_xterm256(138, 180, 248));
        match color {
            Color::Indexed(n) => assert!(n >= 16, "Should be extended color"),
            _ => panic!("Expected indexed color"),
        }
    }

    #[test]
    fn test_near_colors_are_stable() {
        let a = rgb_to_xterm256(80, 80, 80);
        let b = rgb_to_xterm256(82, 82, 82);
        assert_eq!(a, b, "Similar grays should map to same index");
    }

    /// Regression for the Apple Terminal "navy user prompt" bug: the subtle
    /// dark gray-blue user-prompt background `rgb(35,40,50)` must quantize to a
    /// neutral grayscale ramp entry, not a saturated navy cube corner
    /// (index 17 = `(0,0,95)`). Its channels span exactly 15, which the old
    /// `is_grayish` gate (`< 15`) excluded, snapping it to navy on 256-color
    /// terminals.
    #[test]
    fn test_near_neutral_dark_blue_quantizes_to_gray_not_navy() {
        let idx = rgb_to_xterm256(35, 40, 50);
        assert_ne!(idx, 17, "must not snap to saturated navy (0,0,95)");
        assert!(
            (232..=255).contains(&u16::from(idx)),
            "near-neutral dark tone should map to the grayscale ramp, got {idx}"
        );
        let (r, g, b) = indexed_to_rgb(idx);
        assert_eq!((r, g, b), (38, 38, 38), "expected neutral gray ramp entry");
    }

    /// Light blue tints whose blue channel sits exactly between cube steps
    /// (e.g. `header_name` = `rgb(190,210,235)`, blue 235 ties 215/255) must
    /// keep their blue cast instead of collapsing onto the duller teal
    /// neighbor `(175,215,215)`. The old code always rounded ties down, which
    /// dropped blue to equal green and shifted the hue ~33 degrees toward cyan
    /// on 256-color terminals such as Apple Terminal.
    #[test]
    fn test_light_blue_tint_keeps_blue_cast_on_tie() {
        let idx = rgb_to_xterm256(190, 210, 235);
        let (r, g, b) = indexed_to_rgb(idx);
        assert_eq!(
            (r, g, b),
            (175, 215, 255),
            "light blue should stay blue, not become teal (175,215,215)"
        );
        assert!(b > g, "blue channel must remain dominant over green");
    }
