#[cfg(all(target_os = "linux", bwrap_available))]
fn main() {
    std::process::exit(run_bwrap(std::env::args_os()));
}

/// Runs the linked bubblewrap entry point with `args` as its argv.
///
/// This is the safe boundary over the C `bwrap_main`: it keeps the C string
/// storage and the null-terminated pointer array alive for the whole call and
/// returns bubblewrap's own exit code.
#[cfg(all(target_os = "linux", bwrap_available))]
fn run_bwrap<I>(args: I) -> libc::c_int
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    use std::os::raw::c_char;

    extern "C" {
        fn bwrap_main(argc: libc::c_int, argv: *const *const c_char) -> libc::c_int;
    }

    let (cstrings, argv_ptrs) = bwrap_argv(args);

    // SAFETY: `argv_ptrs` is a null-terminated array of pointers into
    // `cstrings`, both of which stay alive until after the call, and the count
    // matches the number of arguments. `bwrap_main` is the C entry point of the
    // linked bubblewrap binary.
    unsafe { bwrap_main(cstrings.len() as libc::c_int, argv_ptrs.as_ptr()) }
}

/// Converts `args` into the C argv that `bwrap_main` expects.
///
/// The returned pointers point into the returned `CString` vector, which the
/// caller must keep alive while the pointers are in use.
#[cfg(all(target_os = "linux", bwrap_available))]
fn bwrap_argv<I>(args: I) -> (Vec<std::ffi::CString>, Vec<*const std::os::raw::c_char>)
where
    I: IntoIterator<Item = std::ffi::OsString>,
{
    use std::ffi::CStr;
    use std::ffi::CString;
    use std::os::raw::c_char;
    use std::os::unix::ffi::OsStrExt;

    let cstrings = args
        .into_iter()
        .map(|arg| {
            CString::new(arg.as_os_str().as_bytes())
                .unwrap_or_else(|err| panic!("failed to convert argv to CString: {err}"))
        })
        .collect::<Vec<_>>();
    let mut argv_ptrs = cstrings
        .iter()
        .map(CString::as_c_str)
        .map(CStr::as_ptr)
        .collect::<Vec<*const c_char>>();
    argv_ptrs.push(std::ptr::null());
    (cstrings, argv_ptrs)
}

#[cfg(all(test, target_os = "linux", bwrap_available))]
mod tests {
    use super::*;
    use std::ffi::OsString;

    #[test]
    fn argv_is_null_terminated_and_points_into_the_cstring_storage() {
        let (cstrings, argv_ptrs) = bwrap_argv([
            OsString::from("bwrap"),
            OsString::from("--ro-bind"),
            OsString::from("/"),
            OsString::from("/"),
        ]);

        assert_eq!(cstrings.len(), 4);
        assert_eq!(argv_ptrs.len(), cstrings.len() + 1);
        for (index, cstring) in cstrings.iter().enumerate() {
            assert!(std::ptr::eq(argv_ptrs[index], cstring.as_ptr()));
        }
        assert!(argv_ptrs[cstrings.len()].is_null());
    }

    #[test]
    fn argv_preserves_non_utf8_arguments() {
        use std::os::unix::ffi::OsStringExt;

        let raw = vec![b'/', 0xF0, 0x9F];
        let (cstrings, _) = bwrap_argv([OsString::from_vec(raw.clone())]);
        assert_eq!(cstrings[0].as_bytes(), raw.as_slice());
    }
}

#[cfg(all(target_os = "linux", not(bwrap_available)))]
fn main() {
    panic!(
        r#"bubblewrap is not available in this build.
Notes:
- ensure the target OS is Linux
- libcap headers must be available via pkg-config
- bubblewrap sources expected at codex-rs/vendor/bubblewrap (default)"#
    );
}

#[cfg(not(target_os = "linux"))]
fn main() {
    use std::io::Write as _;
    if let Err(error) = std::io::stderr().write_all(b"bwrap is only supported on Linux\n") {
        std::process::exit(error.raw_os_error().unwrap_or(1));
    }
    std::process::exit(1);
}
