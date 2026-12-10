//! The Windows daemon's launcher (CON-228, journal#2403). The Scheduled Task runs this at logon:
//! a GUI-subsystem program, so nothing is shown. It starts `multitool.exe daemon` beside it with
//! CREATE_NO_WINDOW, so the daemon has a console with no window and the programs it starts (Claude
//! Code, Codex, git, MCP servers, the agents' commands) share it and show none. The daemon is held
//! in a job object that ends it when this launcher ends, so `schtasks /End` (and with it
//! `multitool daemon restart`) ends both; a terminal the daemon opens for the user breaks away from
//! it. The launcher waits and exits with the daemon's code, so the task's restart on failure holds.
//!
//! Elsewhere it only runs `multitool daemon`: it is installed on Windows alone.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process::{Command, Stdio};

/// multitool beside this launcher.
fn multitool() -> Option<std::path::PathBuf> {
    let here = std::env::current_exe().ok()?;
    let name = if cfg!(windows) { "multitool.exe" } else { "multitool" };
    Some(here.parent()?.join(name)).filter(|p| p.is_file())
}

fn main() {
    let Some(program) = multitool() else { std::process::exit(2) };
    let mut command = Command::new(program);
    command.arg("daemon").stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null());
    #[cfg(windows)]
    {
        use std::os::windows::process::CommandExt;
        command.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);
    }
    let Ok(mut child) = command.spawn() else { std::process::exit(3) };
    #[cfg(windows)]
    let _job = job::hold(&child);
    let code = child.wait().ok().and_then(|status| status.code()).unwrap_or(1);
    std::process::exit(code);
}

#[cfg(windows)]
mod job {
    use std::os::windows::io::AsRawHandle;
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation, SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// The job the daemon runs in: closed (this launcher ended, however), it ends the daemon and its
    /// agents; a process started with CREATE_BREAKAWAY_FROM_JOB leaves it.
    pub struct Job(HANDLE);

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle came from CreateJobObjectW and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    /// Puts the child in a new kill-on-close job. None when Windows refuses: the daemon then runs
    /// as it would have, only not ended with the launcher.
    pub fn hold(child: &std::process::Child) -> Option<Job> {
        // SAFETY: plain Win32 calls on a handle this function owns and on the child's live handle.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }
            let job = Job(handle);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags = JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if SetInformationJobObject(job.0, JobObjectExtendedLimitInformation, (&raw const limits).cast(), size) == 0 {
                return None;
            }
            if AssignProcessToJobObject(job.0, child.as_raw_handle() as HANDLE) == 0 {
                return None;
            }
            Some(job)
        }
    }
}
