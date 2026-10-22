//! Process-tree containment for spawned children.
//!
//! A session owns more than its direct child: shells start pipelines, build tools start
//! compilers, and a killed child can leave those descendants running. On Windows the child is
//! assigned to a job object with `KILL_ON_JOB_CLOSE`, so closing the handle tears down the whole
//! tree. On Unix the child is placed in its own process group and the group is signalled.
//!
//! Portions of this module are adapted from Terax AI
//! (`src-tauri/src/modules/proc/job.rs`), commit
//! `5502f826a6476556182ddbe1466ec2ba94c0fd47`, licensed under Apache-2.0. See
//! `THIRD_PARTY_NOTICES.md`.

use std::io;

/// A handle to the process tree rooted at a spawned child.
///
/// `Drop` closes the Windows job handle, which kills every process still in the job. Unix has
/// no equivalent object, so `Drop` is inert there and [`ProcessTree::terminate`] must be called
/// explicitly. Terminating an already-empty tree is harmless.
pub struct ProcessTree {
    #[cfg(windows)]
    job: Option<JobHandle>,
    #[cfg(unix)]
    pgid: Option<libc::pid_t>,
}

impl ProcessTree {
    /// Attach to a child that is already running.
    ///
    /// On Windows this creates a kill-on-close job object and assigns `pid` to it. Assignment
    /// can fail when the child already belongs to a job that forbids nested jobs; callers should
    /// log the error and continue without containment rather than fail the spawn.
    ///
    /// On Unix `pid` must be a process-group leader. Pipe children are started with
    /// `process_group(0)` and PTY children are session leaders, so the child pid is the group id.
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

    /// Kill every process in the tree. Best-effort: a process that already exited, or one the
    /// operating system refuses to signal, is not an error.
    pub fn terminate(&self) {
        #[cfg(windows)]
        if let Some(job) = &self.job {
            // The return value is deliberately ignored: the job may already be empty.
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(job.0, 1);
            }
        }
        #[cfg(unix)]
        if let Some(pgid) = self.pgid {
            if pgid > 0 {
                // SAFETY: `kill` only reads the integer arguments. A negative pid addresses the
                // process group `pgid`; ESRCH means the group is already gone.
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
struct JobHandle(windows_sys::Win32::Foundation::HANDLE);

#[cfg(windows)]
impl JobHandle {
    fn create_for(pid: u32) -> io::Result<Self> {
        use std::mem::{size_of, zeroed};
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        use windows_sys::Win32::System::JobObjects::{
            AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
            SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
            JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
        };
        use windows_sys::Win32::System::Threading::{
            OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE,
        };

        // SAFETY: the job and process handles are checked before use and closed on every error
        // path. The structures are plain-old-data initialised with `zeroed`.
        unsafe {
            let job = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if job.is_null() || job == INVALID_HANDLE_VALUE {
                return Err(io::Error::last_os_error());
            }

            let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = zeroed();
            info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
            let configured = SetInformationJobObject(
                job,
                JobObjectExtendedLimitInformation,
                &info as *const _ as *const _,
                size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
            );
            if configured == 0 {
                let error = io::Error::last_os_error();
                CloseHandle(job);
                return Err(error);
            }

            let process = OpenProcess(PROCESS_TERMINATE | PROCESS_SET_QUOTA, 0, pid);
            if process.is_null() {
                let error = io::Error::last_os_error();
                CloseHandle(job);
                return Err(error);
            }
            let assigned = AssignProcessToJobObject(job, process);
            let error = (assigned == 0).then(io::Error::last_os_error);
            CloseHandle(process);
            if let Some(error) = error {
                CloseHandle(job);
                return Err(error);
            }
            Ok(Self(job))
        }
    }
}

#[cfg(windows)]
unsafe impl Send for JobHandle {}
#[cfg(windows)]
unsafe impl Sync for JobHandle {}

#[cfg(windows)]
impl Drop for JobHandle {
    fn drop(&mut self) {
        use windows_sys::Win32::Foundation::{CloseHandle, INVALID_HANDLE_VALUE};
        if !self.0.is_null() && self.0 != INVALID_HANDLE_VALUE {
            // SAFETY: the handle was created by `CreateJobObjectW` and is owned by this value.
            unsafe {
                CloseHandle(self.0);
            }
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
        // Give the shell a moment to start its child.
        std::thread::sleep(Duration::from_millis(100));
        tree.terminate();
        assert!(
            wait_for_exit(&mut child),
            "the shell survived the process-group kill"
        );
        // The whole group is gone, so the orphaned sleep cannot outlive it.
        let result = unsafe { libc::kill(-(child.id() as libc::pid_t), 0) };
        assert_eq!(result, -1);
    }
}
