// extracted from C:\Users\PREM KUMAR\Videos\phoenix\crates\phoenix-vitals\src\lib.rs
// original inline module name: unit

    use std::path::PathBuf;

    /// The percentage helper, so the rounding rule is stated once.
    fn percent(used: u64, total: u64) -> f32 {
        if total == 0 {
            0.0
        } else {
            (used as f64 / total as f64 * 100.0) as f32
        }
    }

    #[test]
    fn a_windows_verbatim_path_is_stripped_to_its_plain_form() {
        assert_eq!(
            super::strip_verbatim_prefix(PathBuf::from(r"\\?\C:\dir")),
            PathBuf::from(r"C:\dir")
        );
    }

    #[test]
    fn a_unc_verbatim_path_keeps_its_server_form() {
        assert_eq!(
            super::strip_verbatim_prefix(PathBuf::from(r"\\?\UNC\server\share")),
            PathBuf::from(r"\\server\share")
        );
    }

    #[test]
    fn a_plain_path_is_left_alone() {
        assert_eq!(
            super::strip_verbatim_prefix(PathBuf::from(r"C:\dir")),
            PathBuf::from(r"C:\dir")
        );
    }

    #[test]
    fn a_zero_total_disk_reports_zero_percent() {
        assert_eq!(percent(0, 0), 0.0);
    }

    #[test]
    fn a_half_full_disk_reports_fifty_percent() {
        assert!((percent(500, 1000) - 50.0).abs() < f32::EPSILON);
    }
