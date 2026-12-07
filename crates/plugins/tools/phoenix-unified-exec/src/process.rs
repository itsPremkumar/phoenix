use std::io;

pub struct ProcessTree {
    #[cfg(windows)]
    job: Option<JobHandle>,
    #[cfg(unix)]
    pgid: Option<libc::pid_t>,
}

impl ProcessTree {
    pub fn attach(pid: u32) -> io::Result<Self> {
        #[cfg(windows)]
        {
            let job = JobHandle::create_for(pid)?;
            Ok(Self { job: Some(job) })
        }
        #[cfg(unix)]
        {
            let pgid = (pid > 0).then_some(pid as libc::pid_t);
            Ok(Self { pgid })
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
                // SAFETY: `kill` has no memory-safety preconditions; `pgid` is the
                // process group created for this tree and SIGKILL is a valid signal.
                let result = unsafe { libc::kill(-pgid, libc::SIGKILL) };
                if result != 0 {
                    let error = io::Error::last_os_error();
                    if error.raw_os_error() != Some(libc::ESRCH) {
                        tracing::warn!(pgid, %error, "could not terminate the process group");
                    }
                }
            }
        }
    }
}

#[cfg(windows)]
struct JobHandle(std::os::windows::io::OwnedHandle);

#[cfg(windows)]
impl JobHandle {
    fn create_for(pid: u32) -> io::Result<Self> {
        use std::mem::{size_of, zeroed};
        use std::os::windows::io::{AsRawHandle, FromRawHandle, OwnedHandle};
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        // SAFETY: Every handle returned by the Win32 calls below is checked before use.
        // The job handle is adopted exactly once by `OwnedHandle`, which closes it on
        // every later error path and on drop; the process handle is closed exactly once
        // on every path; and the initialized `JOBOBJECT_EXTENDED_LIMIT_INFORMATION` is
        // passed with its exact size.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() || job == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }
            let job = OwnedHandle::from_raw_handle(job);

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let configured = SetInformationJobObject(
                job.as_raw_handle(),
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if configured == 0 {
                return Err(io::Error::last_os_error());
            }

            let process = OpenProcess(PROCESS_TERMINATE | PROCESS_SET_QUOTA, 0, pid);
            if process.is_null() {
                return Err(io::Error::last_os_error());
            }
            let assigned = AssignProcessToJobObject(job.as_raw_handle(), process);
            let error = (assigned == 0).then(io::Error::last_os_error);
            CloseHandle(process);
            if let Some(error) = error {
                return Err(error);
            }
            Ok(Self(job))
        }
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
                Ok(Some(_)) => return true,
                Ok(None) if Instant::now() < deadline => {
                    std::thread::sleep(Duration::from_millis(25));
                }
                Ok(None) => return false,
                Err(_) => return true,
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
        // SAFETY: `kill` has no memory-safety preconditions; the child id is a live
        // process-group leader and signal 0 only probes existence.
        let result = unsafe { libc::kill(-(child.id() as libc::pid_t), 0) };
        assert_eq!(result, -1);
    }

    #[cfg(windows)]
    #[test]
    fn an_unopenable_pid_reports_the_operating_system_error() {
        let error = ProcessTree::attach(u32::MAX)
            .err()
            .expect("u32::MAX is not an openable process");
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
