use std::io;

#[derive(Debug)]
pub struct ProcessTree {
    #[cfg(windows)]
    job: Option<JobHandle>,
    #[cfg(unix)]
    pgid: Option<libc::pid_t>,
}

impl ProcessTree {
    /// # Errors
    ///
    /// Returns an error when the process cannot be opened or attached to a job
    /// object / process group.
    pub fn attach(pid: u32) -> io::Result<Self> {
        #[cfg(windows)]
        {
            let job = JobHandle::create_for(pid)?;
            Ok(Self { job: Some(job) })
        }
        #[cfg(unix)]
        {
            let group = libc::pid_t::try_from(pid).map_err(|_| {
                io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "a process id must fit in a pid_t",
                )
            })?;
            Ok(Self {
                pgid: (group > 0).then_some(group),
            })
        }
        #[cfg(not(any(windows, unix)))]
        {
            let _ = pid;
            Ok(Self {})
        }
    }

    pub fn terminate(&self) {
        #[cfg(windows)]
        if let Some(job) = &self.job {
            use std::os::windows::io::AsRawHandle;

            // SAFETY: `job` owns a live job-object handle created by
            // `CreateJobObjectW`; `TerminateJobObject` only uses that handle.
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(
                    job.0.as_raw_handle(),
                    1,
                );
            }
        }
        #[cfg(unix)]
        if let Some(pgid) = self.pgid {
            if pgid > 0 {
                if let Err(error) = kill_process_group(pgid, rustix::process::Signal::KILL) {
                    if error.raw_os_error() != Some(libc::ESRCH) {
                        tracing::warn!(pgid, %error, "could not terminate the process group");
                    }
                }
            }
        }
    }
}

#[cfg(unix)]
fn kill_process_group(pgid: i32, signal: rustix::process::Signal) -> io::Result<()> {
    if pgid <= 0 {
        return Err(io::Error::new(
            io::ErrorKind::InvalidInput,
            "a process group id must be positive",
        ));
    }
    // A negative pid addresses the process group; `Pid` is non-zero, so this
    // only fails if `-pgid` were zero, which the positive check above rules out.
    let group = rustix::process::Pid::from_raw(-pgid).ok_or_else(|| {
        io::Error::new(
            io::ErrorKind::InvalidInput,
            "a process group id must fit in a non-zero pid",
        )
    })?;
    rustix::process::kill_process(group, signal).map_err(io::Error::from)
}

#[cfg(windows)]
#[derive(Debug)]
struct JobHandle(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl JobHandle {
    fn create_for(pid: u32) -> io::Result<Self> {
        use std::mem::size_of;
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::Foundation::INVALID_HANDLE_VALUE;
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_BASIC_LIMIT_INFORMATION,
            JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        // SAFETY: `CreateJobObjectW` has no pointer preconditions; null name and
        // attributes request an unnamed job. The result is checked before use.
        let job = unsafe { CreateJobObjectW(std::ptr::null(), std::ptr::null()) };
        if job.is_null() || job == INVALID_HANDLE_VALUE {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `CreateJobObjectW` succeeded, so `job` is an owned job handle;
        // `OwnedHandle` closes it exactly once on every later path and on drop.
        let job = unsafe { OwnedHandle::from_raw_handle(job) };

        let info = JOBOBJECT_EXTENDED_LIMIT_INFORMATION {
            BasicLimitInformation: JOBOBJECT_BASIC_LIMIT_INFORMATION {
                LimitFlags: JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
                ..Default::default()
            },
            ..Default::default()
        };
        // SAFETY: `job` owns a live job handle, `info` is a valid initialized
        // struct, and the size matches the information class.
        let configured = unsafe {
            SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                std::ptr::from_ref(&info).cast(),
                u32::try_from(size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>())
                    .unwrap_or(u32::MAX),
            )
        };
        if configured == 0 {
            return Err(io::Error::last_os_error());
        }

        // SAFETY: `OpenProcess` has no memory-safety preconditions; the result is
        // null or an owned process handle, checked here.
        let process = unsafe { OpenProcess(PROCESS_TERMINATE | PROCESS_SET_QUOTA, 0, pid) };
        if process.is_null() {
            return Err(io::Error::last_os_error());
        }
        // SAFETY: `OpenProcess` succeeded, so `process` is an owned process
        // handle; `OwnedHandle` closes it exactly once on every later path and on
        // drop.
        let process = unsafe { OwnedHandle::from_raw_handle(process) };

        // SAFETY: both handles are live and owned by this frame; the call takes no
        // pointers and has no memory-safety preconditions.
        let assigned =
            unsafe { AssignProcessToJobObject(job.as_raw_handle(), process.as_raw_handle()) };
        if assigned == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(Self(job))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{Duration, Instant};

    fn wait_for_exit(child: &mut std::process::Child) -> bool {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            match child.try_wait() {
                Ok(Some(_)) | Err(_) => return true,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Ok(None) => return false,
            }
        }
    }

    #[cfg(windows)]
    #[test]
    fn an_invalid_pid_cannot_be_attached() {
        assert!(ProcessTree::attach(0xFFFF_FFFE).is_err());
    }

    #[cfg(windows)]
    #[test]
    fn job_handle_is_send_and_sync() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<JobHandle>();
    }

    #[cfg(windows)]
    #[test]
    fn terminate_kills_the_assigned_tree_and_drop_is_idempotent() {
        let mut child = std::process::Command::new("cmd")
            .args(["/C", "ping -n 30 127.0.0.1 > nul"])
            .spawn()
            .expect("spawn cmd.exe");
        let tree = ProcessTree::attach(child.id()).expect("attach job object");
        tree.terminate();
        assert!(wait_for_exit(&mut child), "the child survived termination");
        tree.terminate();
        drop(tree);
    }

    #[cfg(unix)]
    #[test]
    fn process_group_zero_is_rejected() {
        assert!(kill_process_group(0, rustix::process::Signal::KILL).is_err());
    }

    #[cfg(unix)]
    #[test]
    fn terminate_kills_every_process_in_the_group() {
        use std::os::unix::process::CommandExt;

        let mut child = std::process::Command::new("sh")
            .arg("-c")
            .arg("sleep 30 & wait")
            .process_group(0)
            .spawn()
            .expect("spawn shell");
        let tree = ProcessTree::attach(child.id()).expect("attach process group");
        std::thread::sleep(Duration::from_millis(100));
        tree.terminate();
        assert!(
            wait_for_exit(&mut child),
            "the shell survived the process-group kill"
        );
        // The process-group kill must report the group as gone; rustix's
        // test-kill only probes existence.
        let result = rustix::process::Pid::from_raw(child.id().cast_signed())
            .map(rustix::process::test_kill_process_group);
        assert!(matches!(result, Some(Err(_))));
    }

    #[cfg(windows)]
    #[test]
    fn an_unopenable_pid_reports_the_operating_system_error() {
        let error = ProcessTree::attach(u32::MAX).expect_err("u32::MAX is not an openable process");
        assert!(error.raw_os_error().is_some(), "{error}");
    }

    #[cfg(windows)]
    #[test]
    fn terminate_without_an_assigned_job_does_nothing() {
        let tree = ProcessTree { job: None };
        tree.terminate();
        tree.terminate();
    }

    #[cfg(unix)]
    #[test]
    fn attach_of_pid_zero_has_no_process_group() {
        let tree = ProcessTree::attach(0).expect("attach is infallible on unix");
        assert!(tree.pgid.is_none());
    }

    #[cfg(unix)]
    #[test]
    fn terminate_of_a_missing_group_treats_esrch_as_already_gone() {
        // 100_000_000 exceeds every supported platform's pid maximum, so the
        // group cannot exist and `kill` returns ESRCH, which `terminate` ignores.
        let tree = ProcessTree::attach(100_000_000).expect("attach is infallible on unix");
        assert_eq!(tree.pgid, Some(100_000_000));
        tree.terminate();
    }
}
