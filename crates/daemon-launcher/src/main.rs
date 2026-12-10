//! The Windows daemon supervisor and windowless launcher (CON-228, journal#2423).
//!
//! Modes:
//! - `multitool-daemon.exe --service --sid <USER_SID>`: run by the Windows Service Control Manager
//!   (`SERVICE_WIN32_OWN_PROCESS`, `LocalSystem` in Session 0, so no user Windows password is ever
//!   asked for or stored). Finds the logged-on interactive session matching `<USER_SID>` via
//!   `WTSEnumerateSessionsW` + `WTSQueryUserToken`, builds the user's environment block, and spawns
//!   `multitool.exe daemon` as that user in Session 1 with `CREATE_NO_WINDOW` on `winsta0\default`
//!   inside a kill-on-close + breakaway-ok job object.
//! - `multitool-daemon.exe --install-service --sid <USER_SID>`: creates or updates the
//!   `multitool-daemon` Windows Service, configures 5 s failure recovery, grants `<USER_SID>`
//!   non-admin start/stop/query rights on the service DACL, and starts the service.
//! - `multitool-daemon.exe --uninstall-service`: stops and deletes the `multitool-daemon` service.
//! - `multitool-daemon.exe` (no arguments): direct windowless launcher fallback for a Scheduled
//!   Task or background start when UAC elevation was declined.

#![cfg_attr(windows, windows_subsystem = "windows")]

use std::path::PathBuf;
use std::process::{Command, Stdio};

pub const SERVICE_NAME: &str = "multitool-daemon";
const USER_SERVICE_ACE_RIGHTS: &str = "CCLCSWRPWPDTLOCRRC";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Action {
    DirectLaunch,
    RunService { sid: String },
    InstallService { sid: String },
    UninstallService,
}

pub fn is_valid_sid(sid: &str) -> bool {
    let Some(rest) = sid.strip_prefix("S-1-") else { return false };
    !rest.is_empty()
        && rest.split('-').all(|part| !part.is_empty() && part.bytes().all(|b| b.is_ascii_digit()))
}

pub fn parse_args<I, S>(args: I) -> Result<Action, String>
where
    I: IntoIterator<Item = S>,
    S: AsRef<str>,
{
    let items: Vec<String> = args.into_iter().map(|s| s.as_ref().to_string()).collect();
    if items.is_empty() {
        return Ok(Action::DirectLaunch);
    }
    let mut mode: Option<&str> = None;
    let mut sid: Option<String> = None;
    let mut i = 0;
    while i < items.len() {
        match items[i].as_str() {
            "--service" if mode.is_none() => mode = Some("service"),
            "--install-service" if mode.is_none() => mode = Some("install"),
            "--uninstall-service" if mode.is_none() => mode = Some("uninstall"),
            "--sid" => {
                i += 1;
                let Some(val) = items.get(i) else {
                    return Err("--sid requires a Windows SID argument".into());
                };
                sid = Some(val.clone());
            }
            other => return Err(format!("unrecognized argument: {other}")),
        }
        i += 1;
    }
    match mode {
        Some("service") => {
            let sid = sid.ok_or_else(|| "--service requires --sid <USER_SID>".to_string())?;
            if !is_valid_sid(&sid) {
                return Err(format!("invalid Windows SID: {sid}"));
            }
            Ok(Action::RunService { sid })
        }
        Some("install") => {
            let sid = sid.ok_or_else(|| "--install-service requires --sid <USER_SID>".to_string())?;
            if !is_valid_sid(&sid) {
                return Err(format!("invalid Windows SID: {sid}"));
            }
            Ok(Action::InstallService { sid })
        }
        Some("uninstall") => Ok(Action::UninstallService),
        _ => Err("expected --service, --install-service, or --uninstall-service".into()),
    }
}

/// Inserts an explicit Allow ACE granting `sid` start/stop/query permissions on the service DACL
/// idempotently, keeping canonical Windows DACL order (explicit Allow ACEs first).
pub fn add_user_ace_to_sddl(sddl: &str, sid: &str) -> Result<String, String> {
    if !is_valid_sid(sid) {
        return Err(format!("invalid Windows SID: {sid}"));
    }
    let ace = format!("(A;;{USER_SERVICE_ACE_RIGHTS};;;{sid})");
    let cleaned = sddl.replace(&ace, "");
    let Some(d_pos) = cleaned.find("D:") else {
        return Ok(format!("D:{ace}"));
    };
    let after_d = d_pos + 2;
    let flags_len = cleaned[after_d..]
        .bytes()
        .take_while(|b| b.is_ascii_uppercase())
        .count();
    let insert_at = after_d + flags_len;
    let mut out = String::with_capacity(cleaned.len() + ace.len());
    out.push_str(&cleaned[..insert_at]);
    out.push_str(&ace);
    out.push_str(&cleaned[insert_at..]);
    Ok(out)
}

/// `multitool(.exe)` beside this launcher.
fn multitool() -> Option<PathBuf> {
    let here = std::env::current_exe().ok()?;
    let name = if cfg!(windows) { "multitool.exe" } else { "multitool" };
    Some(here.parent()?.join(name)).filter(|p| p.is_file())
}

fn direct_launch() -> ! {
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
    let _job = job::hold_handle(
        std::os::windows::io::AsRawHandle::as_raw_handle(&child) as windows_sys::Win32::Foundation::HANDLE,
    );
    let code = child.wait().ok().and_then(|status| status.code()).unwrap_or(1);
    std::process::exit(code);
}

fn main() {
    let action = match parse_args(std::env::args().skip(1)) {
        Ok(action) => action,
        Err(err) => {
            eprintln!("multitool-daemon: {err}");
            std::process::exit(64);
        }
    };
    match action {
        Action::DirectLaunch => direct_launch(),
        #[cfg(windows)]
        Action::RunService { sid } => {
            if let Err(code) = scm::run_service(&sid) {
                std::process::exit(code);
            }
        }
        #[cfg(windows)]
        Action::InstallService { sid } => {
            if let Err(err) = scm::install_service(&sid) {
                eprintln!("multitool-daemon: {err}");
                std::process::exit(1);
            }
        }
        #[cfg(windows)]
        Action::UninstallService => {
            if let Err(err) = scm::uninstall_service() {
                eprintln!("multitool-daemon: {err}");
                std::process::exit(1);
            }
        }
        #[cfg(not(windows))]
        _ => {
            eprintln!("multitool-daemon: Windows Service flags are supported on Windows only");
            std::process::exit(1);
        }
    }
}

#[cfg(windows)]
mod job {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::System::JobObjects::{
        AssignProcessToJobObject, CreateJobObjectW, JobObjectExtendedLimitInformation,
        SetInformationJobObject, JOBOBJECT_EXTENDED_LIMIT_INFORMATION,
        JOB_OBJECT_LIMIT_BREAKAWAY_OK, JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE,
    };

    /// The job the daemon runs in: closed (this supervisor/launcher ended, however), it ends the
    /// daemon and its agents; a terminal started with `CREATE_BREAKAWAY_FROM_JOB` leaves it.
    pub struct Job(HANDLE);

    impl Drop for Job {
        fn drop(&mut self) {
            // SAFETY: the handle came from CreateJobObjectW and is closed once.
            unsafe { CloseHandle(self.0) };
        }
    }

    pub fn hold_handle(process: HANDLE) -> Option<Job> {
        // SAFETY: plain Win32 calls on a handle this function owns and on the child's live handle.
        unsafe {
            let handle = CreateJobObjectW(std::ptr::null(), std::ptr::null());
            if handle.is_null() {
                return None;
            }
            let job = Job(handle);
            let mut limits: JOBOBJECT_EXTENDED_LIMIT_INFORMATION = std::mem::zeroed();
            limits.BasicLimitInformation.LimitFlags =
                JOB_OBJECT_LIMIT_KILL_ON_JOB_CLOSE | JOB_OBJECT_LIMIT_BREAKAWAY_OK;
            let size = std::mem::size_of::<JOBOBJECT_EXTENDED_LIMIT_INFORMATION>() as u32;
            if SetInformationJobObject(
                job.0,
                JobObjectExtendedLimitInformation,
                (&raw const limits).cast(),
                size,
            ) == 0
            {
                return None;
            }
            if AssignProcessToJobObject(job.0, process) == 0 {
                return None;
            }
            Some(job)
        }
    }
}

#[cfg(windows)]
mod scm {
    use super::{add_user_ace_to_sddl, job, multitool, SERVICE_NAME};
    use std::ffi::c_void;
    use std::path::Path;
    use std::sync::OnceLock;
    use std::sync::atomic::{AtomicIsize, Ordering};
    use windows_sys::Win32::Foundation::{
        CloseHandle, ERROR_SERVICE_ALREADY_RUNNING, GetLastError, HANDLE, LocalFree, NO_ERROR,
        WAIT_OBJECT_0,
    };
    use windows_sys::Win32::Security::Authorization::{
        ConvertSecurityDescriptorToStringSecurityDescriptorW,
        ConvertStringSecurityDescriptorToSecurityDescriptorW, ConvertStringSidToSidW,
        SDDL_REVISION_1,
    };
    use windows_sys::Win32::Security::{
        DACL_SECURITY_INFORMATION, DuplicateTokenEx, EqualSid, GetTokenInformation,
        PSECURITY_DESCRIPTOR, PSID, SecurityImpersonation, TOKEN_USER, TokenPrimary, TokenUser,
    };
    use windows_sys::Win32::System::Environment::{
        CreateEnvironmentBlock, DestroyEnvironmentBlock,
    };
    use windows_sys::Win32::System::RemoteDesktop::{
        WTS_CURRENT_SERVER_HANDLE, WTS_SESSION_INFOW, WTSActive, WTSDisconnected,
        WTSEnumerateSessionsW, WTSFreeMemory, WTSQueryUserToken,
    };
    use windows_sys::Win32::System::Services::{
        ChangeServiceConfig2W, ChangeServiceConfigW, CloseServiceHandle, ControlService,
        CreateServiceW, DeleteService, OpenSCManagerW, OpenServiceW, QueryServiceObjectSecurity,
        QueryServiceStatus, RegisterServiceCtrlHandlerExW, SC_ACTION, SC_ACTION_RESTART, SC_HANDLE,
        SC_MANAGER_ALL_ACCESS, SERVICE_ACCEPT_SESSIONCHANGE, SERVICE_ACCEPT_SHUTDOWN,
        SERVICE_ACCEPT_STOP, SERVICE_ALL_ACCESS, SERVICE_AUTO_START, SERVICE_CONFIG_DESCRIPTION,
        SERVICE_CONFIG_FAILURE_ACTIONS, SERVICE_CONTROL_INTERROGATE, SERVICE_CONTROL_SESSIONCHANGE,
        SERVICE_CONTROL_SHUTDOWN, SERVICE_CONTROL_STOP, SERVICE_DESCRIPTIONW, SERVICE_ERROR_NORMAL,
        SERVICE_FAILURE_ACTIONSW, SERVICE_RUNNING, SERVICE_STATUS, SERVICE_STATUS_HANDLE,
        SERVICE_STOP_PENDING, SERVICE_STOPPED, SERVICE_TABLE_ENTRYW, SERVICE_WIN32_OWN_PROCESS,
        SetServiceObjectSecurity, SetServiceStatus, StartServiceCtrlDispatcherW, StartServiceW,
    };
    use windows_sys::Win32::System::SystemServices::MAXIMUM_ALLOWED;
    use windows_sys::Win32::System::Threading::{
        CREATE_NO_WINDOW, CREATE_UNICODE_ENVIRONMENT, CreateEventW, CreateProcessAsUserW,
        PROCESS_INFORMATION, ResetEvent, STARTUPINFOW, SetEvent, WaitForMultipleObjects,
        WaitForSingleObject,
    };

    static TARGET_SID: OnceLock<String> = OnceLock::new();
    static STATUS_HANDLE: AtomicIsize = AtomicIsize::new(0);
    static STOP_EVENT: AtomicIsize = AtomicIsize::new(0);
    static SESSION_EVENT: AtomicIsize = AtomicIsize::new(0);

    fn wide(s: &str) -> Vec<u16> {
        use std::os::windows::ffi::OsStrExt;
        std::ffi::OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    }

    struct OwnedHandle(HANDLE);
    impl Drop for OwnedHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CloseHandle(self.0) };
            }
        }
    }

    struct ScHandle(SC_HANDLE);
    impl Drop for ScHandle {
        fn drop(&mut self) {
            if !self.0.is_null() {
                unsafe { CloseServiceHandle(self.0) };
            }
        }
    }

    fn report_status(state: u32, controls: u32, exit_code: u32, wait_hint_ms: u32) {
        let raw = STATUS_HANDLE.load(Ordering::SeqCst);
        if raw == 0 {
            return;
        }
        let status = SERVICE_STATUS {
            dwServiceType: SERVICE_WIN32_OWN_PROCESS,
            dwCurrentState: state,
            dwControlsAccepted: controls,
            dwWin32ExitCode: exit_code,
            dwServiceSpecificExitCode: 0,
            dwCheckPoint: 0,
            dwWaitHint: wait_hint_ms,
        };
        unsafe { SetServiceStatus(raw as SERVICE_STATUS_HANDLE, &raw const status) };
    }

    unsafe extern "system" fn control_handler(
        control: u32,
        _event_type: u32,
        _event_data: *mut c_void,
        _context: *mut c_void,
    ) -> u32 {
        match control {
            SERVICE_CONTROL_STOP | SERVICE_CONTROL_SHUTDOWN => {
                report_status(SERVICE_STOP_PENDING, 0, NO_ERROR, 10_000);
                let ev = STOP_EVENT.load(Ordering::SeqCst) as HANDLE;
                if !ev.is_null() {
                    unsafe { SetEvent(ev) };
                }
                NO_ERROR
            }
            SERVICE_CONTROL_SESSIONCHANGE => {
                let ev = SESSION_EVENT.load(Ordering::SeqCst) as HANDLE;
                if !ev.is_null() {
                    unsafe { SetEvent(ev) };
                }
                NO_ERROR
            }
            SERVICE_CONTROL_INTERROGATE => NO_ERROR,
            _ => NO_ERROR,
        }
    }

    pub fn run_service(sid: &str) -> Result<(), i32> {
        let _ = TARGET_SID.set(sid.to_string());
        let mut name = wide(SERVICE_NAME);
        let table = [
            SERVICE_TABLE_ENTRYW {
                lpServiceName: name.as_mut_ptr(),
                lpServiceProc: Some(service_main),
            },
            SERVICE_TABLE_ENTRYW {
                lpServiceName: std::ptr::null_mut(),
                lpServiceProc: None,
            },
        ];
        let ok = unsafe { StartServiceCtrlDispatcherW(table.as_ptr()) };
        if ok == 0 {
            Err(unsafe { GetLastError() } as i32)
        } else {
            Ok(())
        }
    }

    unsafe extern "system" fn service_main(_argc: u32, _argv: *mut *mut u16) {
        let name = wide(SERVICE_NAME);
        let handle = unsafe {
            RegisterServiceCtrlHandlerExW(name.as_ptr(), Some(control_handler), std::ptr::null())
        };
        if handle.is_null() {
            return;
        }
        STATUS_HANDLE.store(handle as isize, Ordering::SeqCst);

        let stop_ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        let sess_ev = unsafe { CreateEventW(std::ptr::null(), 1, 0, std::ptr::null()) };
        if stop_ev.is_null() || sess_ev.is_null() {
            report_status(SERVICE_STOPPED, 0, 1, 0);
            return;
        }
        let _stop_guard = OwnedHandle(stop_ev);
        let _sess_guard = OwnedHandle(sess_ev);
        STOP_EVENT.store(stop_ev as isize, Ordering::SeqCst);
        SESSION_EVENT.store(sess_ev as isize, Ordering::SeqCst);

        let accepted = SERVICE_ACCEPT_STOP | SERVICE_ACCEPT_SHUTDOWN | SERVICE_ACCEPT_SESSIONCHANGE;
        report_status(SERVICE_RUNNING, accepted, NO_ERROR, 0);

        let Some(program) = multitool() else {
            report_status(SERVICE_STOPPED, 0, 2, 0);
            return;
        };
        let target_sid = TARGET_SID.get().map(String::as_str).unwrap_or_default();

        loop {
            if unsafe { WaitForSingleObject(stop_ev, 0) } == WAIT_OBJECT_0 {
                break;
            }
            unsafe { ResetEvent(sess_ev) };
            match find_user_primary_token(target_sid) {
                Some(primary_token) => {
                    if let Some((proc_handle, job_guard)) =
                        spawn_as_user(&primary_token, &program, &["daemon"])
                    {
                        let handles = [stop_ev, proc_handle.0];
                        let waited = unsafe {
                            WaitForMultipleObjects(2, handles.as_ptr(), 0, u32::MAX)
                        };
                        if waited == WAIT_OBJECT_0 {
                            // SCM asked to stop: tell the daemon cleanly, then drop the Job to reap any stragglers.
                            if let Some((stop_proc, _stop_job)) =
                                spawn_as_user(&primary_token, &program, &["daemon", "stop"])
                            {
                                unsafe { WaitForSingleObject(stop_proc.0, 4_000) };
                            }
                            unsafe { WaitForSingleObject(proc_handle.0, 1_500) };
                            drop(job_guard);
                            drop(proc_handle);
                            break;
                        }
                        // Daemon exited unexpectedly: drop job and wait 2 s (interruptible by stop_ev) before respawning.
                        drop(job_guard);
                        drop(proc_handle);
                        if unsafe { WaitForSingleObject(stop_ev, 2_000) } == WAIT_OBJECT_0 {
                            break;
                        }
                    } else if unsafe { WaitForSingleObject(stop_ev, 3_000) } == WAIT_OBJECT_0 {
                        break;
                    }
                }
                None => {
                    // User not logged into an interactive session yet (e.g. boot lock screen): wait quietly.
                    let handles = [stop_ev, sess_ev];
                    let waited = unsafe { WaitForMultipleObjects(2, handles.as_ptr(), 0, 2_000) };
                    if waited == WAIT_OBJECT_0 {
                        break;
                    }
                }
            }
        }

        report_status(SERVICE_STOPPED, 0, NO_ERROR, 0);
    }

    fn token_matches_sid(token: HANDLE, expected_sid: PSID) -> bool {
        let mut needed = 0u32;
        unsafe { GetTokenInformation(token, TokenUser, std::ptr::null_mut(), 0, &raw mut needed) };
        if needed == 0 {
            return false;
        }
        let mut buf = vec![0u8; needed as usize];
        let ok = unsafe {
            GetTokenInformation(
                token,
                TokenUser,
                buf.as_mut_ptr().cast(),
                needed,
                &raw mut needed,
            )
        };
        if ok == 0 {
            return false;
        }
        let tu = unsafe { &*(buf.as_ptr() as *const TOKEN_USER) };
        unsafe { EqualSid(tu.User.Sid, expected_sid) != 0 }
    }

    fn find_user_primary_token(sid_str: &str) -> Option<OwnedHandle> {
        let wide_sid = wide(sid_str);
        let mut expected_sid: PSID = std::ptr::null_mut();
        if unsafe { ConvertStringSidToSidW(wide_sid.as_ptr(), &raw mut expected_sid) } == 0
            || expected_sid.is_null()
        {
            return None;
        }
        struct LocalMem(*mut c_void);
        impl Drop for LocalMem {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe { LocalFree(self.0) };
                }
            }
        }
        let _sid_guard = LocalMem(expected_sid);

        let mut sessions_ptr: *mut WTS_SESSION_INFOW = std::ptr::null_mut();
        let mut count = 0u32;
        if unsafe {
            WTSEnumerateSessionsW(
                WTS_CURRENT_SERVER_HANDLE,
                0,
                1,
                &raw mut sessions_ptr,
                &raw mut count,
            )
        } == 0
            || sessions_ptr.is_null()
        {
            return None;
        }
        struct WtsMem(*mut c_void);
        impl Drop for WtsMem {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe { WTSFreeMemory(self.0) };
                }
            }
        }
        let _wts_guard = WtsMem(sessions_ptr.cast());
        let sessions = unsafe { std::slice::from_raw_parts(sessions_ptr, count as usize) };

        // Prefer WTSActive sessions first, then WTSDisconnected (e.g. locked screen after logon).
        for wanted_state in [WTSActive, WTSDisconnected] {
            for s in sessions {
                if s.SessionId == 0 || s.State != wanted_state {
                    continue;
                }
                let mut user_token: HANDLE = std::ptr::null_mut();
                if unsafe { WTSQueryUserToken(s.SessionId, &raw mut user_token) } == 0
                    || user_token.is_null()
                {
                    continue;
                }
                let user_token = OwnedHandle(user_token);
                if !token_matches_sid(user_token.0, expected_sid) {
                    continue;
                }
                let mut primary: HANDLE = std::ptr::null_mut();
                let dup_ok = unsafe {
                    DuplicateTokenEx(
                        user_token.0,
                        MAXIMUM_ALLOWED,
                        std::ptr::null(),
                        SecurityImpersonation,
                        TokenPrimary,
                        &raw mut primary,
                    )
                };
                if dup_ok != 0 && !primary.is_null() {
                    return Some(OwnedHandle(primary));
                }
            }
        }
        None
    }

    fn spawn_as_user(
        primary_token: &OwnedHandle,
        program: &Path,
        args: &[&str],
    ) -> Option<(OwnedHandle, Option<job::Job>)> {
        let mut env_block: *mut c_void = std::ptr::null_mut();
        if unsafe { CreateEnvironmentBlock(&raw mut env_block, primary_token.0, 0) } == 0 {
            env_block = std::ptr::null_mut();
        }
        struct EnvGuard(*mut c_void);
        impl Drop for EnvGuard {
            fn drop(&mut self) {
                if !self.0.is_null() {
                    unsafe { DestroyEnvironmentBlock(self.0) };
                }
            }
        }
        let _env_guard = EnvGuard(env_block);

        let app = wide(&program.to_string_lossy());
        let mut cmdline_str = format!("\"{}\"", program.display());
        for a in args {
            cmdline_str.push(' ');
            cmdline_str.push_str(a);
        }
        let mut cmdline = wide(&cmdline_str);
        let mut desktop = wide("winsta0\\default");
        let work_dir = program.parent().map(|p| wide(&p.to_string_lossy()));

        let mut si: STARTUPINFOW = unsafe { std::mem::zeroed() };
        si.cb = std::mem::size_of::<STARTUPINFOW>() as u32;
        si.lpDesktop = desktop.as_mut_ptr();
        let mut pi: PROCESS_INFORMATION = unsafe { std::mem::zeroed() };

        let mut flags = CREATE_NO_WINDOW;
        if !env_block.is_null() {
            flags |= CREATE_UNICODE_ENVIRONMENT;
        }
        let ok = unsafe {
            CreateProcessAsUserW(
                primary_token.0,
                app.as_ptr(),
                cmdline.as_mut_ptr(),
                std::ptr::null(),
                std::ptr::null(),
                0,
                flags,
                env_block,
                work_dir.as_ref().map_or(std::ptr::null(), |d| d.as_ptr()),
                &raw const si,
                &raw mut pi,
            )
        };
        if ok == 0 {
            return None;
        }
        let _thread = OwnedHandle(pi.hThread);
        let proc_handle = OwnedHandle(pi.hProcess);
        let held_job = job::hold_handle(proc_handle.0);
        Some((proc_handle, held_job))
    }

    pub fn install_service(sid: &str) -> Result<(), String> {
        let exe = std::env::current_exe().map_err(|e| format!("current_exe: {e}"))?;
        let bin_path = format!("\"{}\" --service --sid {}", exe.display(), sid);
        let scm = ScHandle(unsafe {
            OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ALL_ACCESS)
        });
        if scm.0.is_null() {
            return Err(format!(
                "OpenSCManagerW failed with error {} (run elevated to register the Windows Service)",
                unsafe { GetLastError() }
            ));
        }

        let name = wide(SERVICE_NAME);
        let display = wide("harness-multitool daemon");
        let bin_wide = wide(&bin_path);

        let existing = unsafe { OpenServiceW(scm.0, name.as_ptr(), SERVICE_ALL_ACCESS) };
        let service = if !existing.is_null() {
            let svc = ScHandle(existing);
            stop_and_wait(svc.0, 10_000);
            let ok = unsafe {
                ChangeServiceConfigW(
                    svc.0,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    bin_wide.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    wide("LocalSystem").as_ptr(),
                    std::ptr::null(),
                    display.as_ptr(),
                )
            };
            if ok == 0 {
                return Err(format!("ChangeServiceConfigW failed: {}", unsafe { GetLastError() }));
            }
            svc
        } else {
            let created = unsafe {
                CreateServiceW(
                    scm.0,
                    name.as_ptr(),
                    display.as_ptr(),
                    SERVICE_ALL_ACCESS,
                    SERVICE_WIN32_OWN_PROCESS,
                    SERVICE_AUTO_START,
                    SERVICE_ERROR_NORMAL,
                    bin_wide.as_ptr(),
                    std::ptr::null(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    std::ptr::null(),
                    std::ptr::null(),
                )
            };
            if created.is_null() {
                return Err(format!("CreateServiceW failed: {}", unsafe { GetLastError() }));
            }
            ScHandle(created)
        };

        // Description
        let mut desc_text = wide(
            "Runs the harness-multitool daemon in the logged-on user's session with no console window (CON-228).",
        );
        let desc = SERVICE_DESCRIPTIONW { lpDescription: desc_text.as_mut_ptr() };
        unsafe {
            ChangeServiceConfig2W(
                service.0,
                SERVICE_CONFIG_DESCRIPTION,
                (&raw const desc).cast(),
            );
        }

        // Failure actions: restart after 5 s on unexpected supervisor crash.
        let mut actions = [
            SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5_000 },
            SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5_000 },
            SC_ACTION { Type: SC_ACTION_RESTART, Delay: 5_000 },
        ];
        let failure = SERVICE_FAILURE_ACTIONSW {
            dwResetPeriod: 60,
            lpRebootMsg: std::ptr::null_mut(),
            lpCommand: std::ptr::null_mut(),
            cActions: actions.len() as u32,
            lpsaActions: actions.as_mut_ptr(),
        };
        unsafe {
            ChangeServiceConfig2W(
                service.0,
                SERVICE_CONFIG_FAILURE_ACTIONS,
                (&raw const failure).cast(),
            );
        }

        grant_user_service_dacl(service.0, sid)?;

        let started = unsafe { StartServiceW(service.0, 0, std::ptr::null()) };
        if started == 0 {
            let err = unsafe { GetLastError() };
            if err != ERROR_SERVICE_ALREADY_RUNNING {
                return Err(format!("StartServiceW failed: {err}"));
            }
        }
        Ok(())
    }

    fn grant_user_service_dacl(service: SC_HANDLE, sid: &str) -> Result<(), String> {
        let mut needed = 0u32;
        unsafe {
            QueryServiceObjectSecurity(
                service,
                DACL_SECURITY_INFORMATION,
                std::ptr::null_mut(),
                0,
                &raw mut needed,
            );
        }
        if needed == 0 {
            return Err(format!("QueryServiceObjectSecurity size failed: {}", unsafe {
                GetLastError()
            }));
        }
        let mut sd_buf = vec![0u8; needed as usize];
        let ok = unsafe {
            QueryServiceObjectSecurity(
                service,
                DACL_SECURITY_INFORMATION,
                sd_buf.as_mut_ptr().cast(),
                needed,
                &raw mut needed,
            )
        };
        if ok == 0 {
            return Err(format!("QueryServiceObjectSecurity failed: {}", unsafe {
                GetLastError()
            }));
        }

        let mut sddl_ptr: *mut u16 = std::ptr::null_mut();
        let mut sddl_len = 0u32;
        let conv_ok = unsafe {
            ConvertSecurityDescriptorToStringSecurityDescriptorW(
                sd_buf.as_mut_ptr().cast(),
                SDDL_REVISION_1,
                DACL_SECURITY_INFORMATION,
                &raw mut sddl_ptr,
                &raw mut sddl_len,
            )
        };
        if conv_ok == 0 || sddl_ptr.is_null() {
            return Err(format!(
                "ConvertSecurityDescriptorToStringSecurityDescriptorW failed: {}",
                unsafe { GetLastError() }
            ));
        }
        let cur_sddl = unsafe {
            let mut n = 0usize;
            while *sddl_ptr.add(n) != 0 {
                n += 1;
            }
            let s = String::from_utf16_lossy(std::slice::from_raw_parts(sddl_ptr, n));
            LocalFree(sddl_ptr.cast());
            s
        };

        let updated_sddl = add_user_ace_to_sddl(&cur_sddl, sid)?;
        let wide_sddl = wide(&updated_sddl);
        let mut new_sd: PSECURITY_DESCRIPTOR = std::ptr::null_mut();
        let mut new_sd_len = 0u32;
        let parse_ok = unsafe {
            ConvertStringSecurityDescriptorToSecurityDescriptorW(
                wide_sddl.as_ptr(),
                SDDL_REVISION_1,
                &raw mut new_sd,
                &raw mut new_sd_len,
            )
        };
        if parse_ok == 0 || new_sd.is_null() {
            return Err(format!(
                "ConvertStringSecurityDescriptorToSecurityDescriptorW failed: {}",
                unsafe { GetLastError() }
            ));
        }
        let set_ok =
            unsafe { SetServiceObjectSecurity(service, DACL_SECURITY_INFORMATION, new_sd) };
        let set_err = unsafe { GetLastError() };
        unsafe { LocalFree(new_sd) };
        if set_ok == 0 {
            return Err(format!("SetServiceObjectSecurity failed: {set_err}"));
        }
        Ok(())
    }

    fn stop_and_wait(service: SC_HANDLE, timeout_ms: u64) {
        let mut status: SERVICE_STATUS = unsafe { std::mem::zeroed() };
        unsafe { ControlService(service, SERVICE_CONTROL_STOP, &raw mut status) };
        let deadline = std::time::Instant::now() + std::time::Duration::from_millis(timeout_ms);
        while std::time::Instant::now() < deadline {
            if unsafe { QueryServiceStatus(service, &raw mut status) } == 0
                || status.dwCurrentState == SERVICE_STOPPED
            {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(200));
        }
    }

    pub fn uninstall_service() -> Result<(), String> {
        let scm = ScHandle(unsafe {
            OpenSCManagerW(std::ptr::null(), std::ptr::null(), SC_MANAGER_ALL_ACCESS)
        });
        if scm.0.is_null() {
            return Err(format!(
                "OpenSCManagerW failed with error {} (run elevated to remove the Windows Service)",
                unsafe { GetLastError() }
            ));
        }
        let name = wide(SERVICE_NAME);
        let svc = ScHandle(unsafe { OpenServiceW(scm.0, name.as_ptr(), SERVICE_ALL_ACCESS) });
        if svc.0.is_null() {
            return Ok(());
        }
        stop_and_wait(svc.0, 10_000);
        if unsafe { DeleteService(svc.0) } == 0 {
            return Err(format!("DeleteService failed: {}", unsafe { GetLastError() }));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cli_args_parse_service_install_uninstall_and_direct_modes() {
        let sid = "S-1-5-21-3623811015-3361044348-30300820-1013";
        assert_eq!(parse_args(Vec::<&str>::new()).unwrap(), Action::DirectLaunch);
        assert_eq!(
            parse_args(["--service", "--sid", sid]).unwrap(),
            Action::RunService { sid: sid.into() }
        );
        assert_eq!(
            parse_args(["--install-service", "--sid", sid]).unwrap(),
            Action::InstallService { sid: sid.into() }
        );
        assert_eq!(parse_args(["--uninstall-service"]).unwrap(), Action::UninstallService);
        assert!(parse_args(["--service"]).is_err());
        assert!(parse_args(["--install-service", "--sid", "bad;sid"]).is_err());
        assert!(parse_args(["--unknown"]).is_err());
    }

    #[test]
    fn sddl_ace_insertion_is_canonical_and_idempotent() {
        let sid = "S-1-5-21-111-222-333-1001";
        let base = "D:(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)";
        let once = add_user_ace_to_sddl(base, sid).unwrap();
        assert_eq!(
            once,
            "D:(A;;CCLCSWRPWPDTLOCRRC;;;S-1-5-21-111-222-333-1001)(A;;CCLCSWRPWPDTLOCRRC;;;SY)(A;;CCDCLCSWRPWPDTLOCRSDRCWDWO;;;BA)"
        );
        let twice = add_user_ace_to_sddl(&once, sid).unwrap();
        assert_eq!(once, twice, "adding the same SID twice must not duplicate the ACE");

        let with_flags = "D:AI(A;;CCLCSWRPWPDTLOCRRC;;;SY)";
        assert_eq!(
            add_user_ace_to_sddl(with_flags, sid).unwrap(),
            "D:AI(A;;CCLCSWRPWPDTLOCRRC;;;S-1-5-21-111-222-333-1001)(A;;CCLCSWRPWPDTLOCRRC;;;SY)"
        );
    }
}
