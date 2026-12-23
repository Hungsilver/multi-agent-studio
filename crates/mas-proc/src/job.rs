//! Windows Job Objects: processes assigned to a [`JobGroup`] (and everything
//! they spawn) are killed when the group is dropped or the app exits, even on
//! a crash instead of relying only on best-effort `taskkill /T /F`.

use std::process::{Command, Stdio};
#[cfg(windows)]
use std::time::{Duration, Instant};

/// Directly terminate a single process by PID.
pub fn terminate_pid(pid: u32) -> bool {
    #[cfg(windows)]
    {
        if pid <= 4 {
            return false;
        }
        use windows_sys::Win32::Foundation::CloseHandle;
        use windows_sys::Win32::System::Threading::{OpenProcess, TerminateProcess, PROCESS_TERMINATE};
        unsafe {
            let h = OpenProcess(PROCESS_TERMINATE, 0, pid);
            if h.is_null() {
                return false;
            }
            let ok = TerminateProcess(h, 1) != 0;
            CloseHandle(h);
            ok
        }
    }
    #[cfg(not(windows))]
    {
        Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status()
            .map(|s| s.success())
            .unwrap_or(false)
    }
}

/// Kill a process and its descendants.
pub fn kill_tree(pid: u32) {
    #[cfg(windows)]
    {
        if pid <= 4 {
            return;
        }
        use std::os::windows::process::CommandExt;
        // Fallback for processes that are not in a job (e.g. detached dev apps).
        let spawned = Command::new("taskkill.exe")
            .args(["/PID", &pid.to_string(), "/T", "/F"])
            .creation_flags(crate::CREATE_NO_WINDOW)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .spawn();
        match spawned {
            Ok(mut child) => {
                let deadline = Instant::now() + Duration::from_secs(4);
                loop {
                    match child.try_wait() {
                        Ok(Some(status)) => {
                            if !status.success() {
                                let _ = terminate_pid(pid);
                            }
                            return;
                        }
                        Ok(None) => {
                            if Instant::now() >= deadline {
                                let _ = child.kill();
                                let _ = child.wait();
                                let _ = terminate_pid(pid);
                                return;
                            }
                            std::thread::sleep(Duration::from_millis(50));
                        }
                        Err(_) => {
                            let _ = child.kill();
                            let _ = child.wait();
                            let _ = terminate_pid(pid);
                            return;
                        }
                    }
                }
            }
            Err(_) => {
                let _ = terminate_pid(pid);
            }
        }
    }
    #[cfg(not(windows))]
    {
        let _ = Command::new("kill")
            .args(["-9", &pid.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .status();
    }
}

#[cfg(windows)]
mod imp {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject,
        TerminateJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };
    use windows_sys::Win32::System::Threading::{OpenProcess, PROCESS_SET_QUOTA, PROCESS_TERMINATE};

    pub struct Job(HANDLE);
    unsafe impl Send for Job {}
    unsafe impl Sync for Job {}

    impl Job {
        pub fn new() -> Option<Self> {
            unsafe {
                let h = CreateJobObjectW(std::ptr::null(), std::ptr::null());
                if h.is_null() {
                    return None;
                }
                let mut info: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
                info.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE;
                let ok = SetInformationJobObject(
                    h,
                    JobObjectExtendedLimitInformation,
                    &info as *const _ as *const _,
                    std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32,
                );
                if ok == 0 {
                    CloseHandle(h);
                    return None;
                }
                Some(Self(h))
            }
        }

        pub fn assign(&self, pid: u32) -> bool {
            unsafe {
                let p = OpenProcess(PROCESS_SET_QUOTA | PROCESS_TERMINATE, 0, pid);
                if p.is_null() {
                    return false;
                }
                let ok = AssignProcessToJobObject(self.0, p) != 0;
                CloseHandle(p);
                ok
            }
        }

        pub fn terminate(&self) {
            unsafe {
                TerminateJobObject(self.0, 1);
            }
        }
    }

    impl Drop for Job {
        fn drop(&mut self) {
            unsafe {
                CloseHandle(self.0);
            }
        }
    }
}

/// A set of processes that live and die together.
pub struct JobGroup {
    #[cfg(windows)]
    job: Option<imp::Job>,
}

impl Default for JobGroup {
    fn default() -> Self {
        Self::new()
    }
}

impl JobGroup {
    pub fn new() -> Self {
        #[cfg(windows)]
        {
            let job = imp::Job::new();
            if job.is_none() {
                tracing::warn!("CreateJobObject failed; falling back to taskkill");
            }
            Self { job }
        }
        #[cfg(not(windows))]
        Self {}
    }

    /// Put `pid` (and its future children) in the group. Returns false if not possible.
    pub fn assign(&self, pid: u32) -> bool {
        #[cfg(windows)]
        {
            self.job.as_ref().map(|j| j.assign(pid)).unwrap_or(false)
        }
        #[cfg(not(windows))]
        {
            let _ = pid;
            false
        }
    }

    /// Kill every process in the group now.
    pub fn terminate(&self) {
        #[cfg(windows)]
        if let Some(j) = &self.job {
            j.terminate();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kill_tree_terminates_spawned_child_quickly() {
        let mut child = if cfg!(windows) {
            let mut c = Command::new("cmd.exe");
            c.args(["/C", "ping -n 30 127.0.0.1 >nul"]);
            #[cfg(windows)]
            {
                use std::os::windows::process::CommandExt;
                c.creation_flags(crate::CREATE_NO_WINDOW);
            }
            c
        } else {
            let mut c = Command::new("sleep");
            c.arg("30");
            c
        }
        .stdin(Stdio::null())
        .stdout(Stdio::null())
        .stderr(Stdio::null())
        .spawn()
        .expect("spawn child");

        let pid = child.id();
        let start = std::time::Instant::now();
        kill_tree(pid);
        assert!(start.elapsed() < std::time::Duration::from_secs(5), "kill_tree took too long: {:?}", start.elapsed());

        let deadline = std::time::Instant::now() + std::time::Duration::from_secs(3);
        let exited = loop {
            match child.try_wait().expect("try_wait") {
                Some(_) => break true,
                None if std::time::Instant::now() >= deadline => break false,
                None => std::thread::sleep(std::time::Duration::from_millis(50)),
            }
        };
        if !exited {
            let _ = child.kill();
            let _ = child.wait();
        }
        assert!(exited, "child process {pid} did not terminate after kill_tree");
    }
}
