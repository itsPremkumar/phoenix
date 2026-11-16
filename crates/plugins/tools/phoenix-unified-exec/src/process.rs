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
            unsafe {
                windows_sys::Win32::System::JobObjects::TerminateJobObject(job.0, 1);
            }
        }
        #[cfg(unix)]
        if let Some(pgid) = self.pgid {
            if pgid > 0 {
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
        std::thread::sleep(Duration::from_millis(100));
        tree.terminate();
        assert!(
            wait_for_exit(&mut child),
            "the shell survived the process-group kill"
        );
        let result = unsafe { libc::kill(-(child.id() as libc::pid_t), 0) };
        assert_eq!(result, -1);
    }
}
