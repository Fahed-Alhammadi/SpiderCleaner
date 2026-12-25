//! The calls to Windows. The only module of the workspace with `unsafe`.
//!
//! Every `unsafe` block holds one call and says why it is sound. Handles are owned by
//! [`Handle`], which closes them once. Nothing here decides anything: the caller says which
//! program and which arguments, and this module starts it and reports.

use crate::cmdline;
use spidercleaner_core::{MutationPermit, PermitScope};
use std::ffi::c_void;
use std::ptr;
use windows_sys::Win32::Foundation::{
    CloseHandle, ERROR_ACCESS_DENIED, ERROR_BAD_CONFIGURATION, ERROR_CANCELLED,
    ERROR_ELEVATION_REQUIRED, ERROR_FILE_NOT_FOUND, ERROR_INVALID_PARAMETER, ERROR_MORE_DATA,
    ERROR_NO_MORE_ITEMS, ERROR_PATH_NOT_FOUND, ERROR_SUCCESS, ERROR_UNKNOWN_PRODUCT, GetLastError,
    HANDLE, WAIT_OBJECT_0, WAIT_TIMEOUT,
};
use windows_sys::Win32::Security::{
    GetTokenInformation, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
};
use windows_sys::Win32::Storage::FileSystem::GetDriveTypeW;
use windows_sys::Win32::System::ApplicationInstallationAndServicing::{
    MSIINSTALLCONTEXT, MSIINSTALLCONTEXT_ALL, MSIINSTALLCONTEXT_MACHINE,
    MSIINSTALLCONTEXT_USERMANAGED, MSIINSTALLCONTEXT_USERUNMANAGED, MsiEnumProductsExW,
};
use windows_sys::Win32::System::Com::{
    COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoInitializeEx, CoUninitialize,
};
use windows_sys::Win32::System::JobObjects::{
    AssignProcessToJobObject, CreateJobObjectW, JOBOBJECT_BASIC_ACCOUNTING_INFORMATION,
    JobObjectBasicAccountingInformation, QueryInformationJobObject,
};
use windows_sys::Win32::System::SystemInformation::GetSystemDirectoryW;
use windows_sys::Win32::System::Threading::{
    CREATE_SUSPENDED, CREATE_UNICODE_ENVIRONMENT, CreateProcessW, GetCurrentProcess,
    GetExitCodeProcess, OpenProcessToken, PROCESS_INFORMATION, ResumeThread, STARTUPINFOW,
    TerminateProcess, WaitForSingleObject,
};
use windows_sys::Win32::UI::Shell::{
    SEE_MASK_FLAG_NO_UI, SEE_MASK_NOASYNC, SEE_MASK_NOCLOSEPROCESS, SHELLEXECUTEINFOW,
    ShellExecuteExW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

/// Why a program was not started.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum StartError {
    /// The permit is not one for real folders. Nothing was started.
    NoPermit,
    /// The program path or an argument cannot be handed to Windows (a NUL character, a double
    /// quote in the path, too long).
    BadInput,
    NotFound,
    AccessDenied,
    /// Windows says the program needs more rights (error 740), and the caller did not allow
    /// the second start through the shell.
    NeedsMoreRights,
    /// The person said no to the system's own question (error 1223). Nothing was started.
    Refused,
    /// Any other error code of Windows.
    Os(u32),
}

/// What one look at a started program found.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Progress {
    /// The program, or something it started, is still running.
    Running,
    /// Everything this handle can see has ended. The code is the first program's, `None` when
    /// Windows gave none.
    Ended { exit_code: Option<u32> },
}

/// A handle of Windows that is closed exactly once. Kept as a number, so the type can cross
/// threads without an `unsafe impl`.
#[derive(Debug)]
struct Handle(usize);

impl Handle {
    fn new(raw: HANDLE) -> Option<Self> {
        if raw.is_null() {
            None
        } else {
            Some(Self(raw as usize))
        }
    }

    fn raw(&self) -> HANDLE {
        self.0 as HANDLE
    }
}

impl Drop for Handle {
    fn drop(&mut self) {
        // SAFETY: the handle came from Windows, is not null, is owned by this value alone and
        // is closed nowhere else.
        unsafe { CloseHandle(self.raw()) };
    }
}

/// One started program.
///
/// Dropping it stops nothing: the program and everything it started keep running. The job is
/// made without the "end everything when the job is closed" limit, on purpose. A half-finished
/// uninstall is worse than one nobody waits for.
#[derive(Debug)]
pub struct Started {
    process: Option<Handle>,
    /// The job the program was put into before its first instruction ran. `None` when the
    /// program was started through the shell with more rights: such a program cannot be put
    /// into a job of ours.
    job: Option<Handle>,
    exit_code: Option<u32>,
    process_ended: bool,
}

impl Started {
    /// Whether programs that the first one starts are seen too. False for a start through the
    /// shell: then only the first program is watched.
    pub fn sees_children(&self) -> bool {
        self.job.is_some()
    }

    /// Looks once and does not wait.
    pub fn poll(&mut self) -> Progress {
        if !self.process_ended {
            let Some(process) = &self.process else {
                // The shell started something and gave no handle. There is nothing to watch.
                self.process_ended = true;
                return Progress::Ended { exit_code: None };
            };
            // SAFETY: `process` is an open process handle owned by `self`. A wait of zero
            // milliseconds only reads its state.
            let waited = unsafe { WaitForSingleObject(process.raw(), 0) };
            if waited == WAIT_TIMEOUT {
                return Progress::Running;
            }
            self.process_ended = true;
            if waited == WAIT_OBJECT_0 {
                let mut code = 0u32;
                // SAFETY: `process` is an open process handle and `code` is a valid place for
                // one `u32`, alive for the whole call.
                let ok = unsafe { GetExitCodeProcess(process.raw(), &mut code) };
                if ok != 0 {
                    self.exit_code = Some(code);
                }
            }
        }
        match &self.job {
            Some(job) if active_processes(job) != Some(0) => Progress::Running,
            _ => Progress::Ended {
                exit_code: self.exit_code,
            },
        }
    }
}

/// How many programs of the job are running. `None` when Windows would not say.
fn active_processes(job: &Handle) -> Option<u32> {
    let mut info = JOBOBJECT_BASIC_ACCOUNTING_INFORMATION::default();
    let size = u32::try_from(size_of::<JOBOBJECT_BASIC_ACCOUNTING_INFORMATION>()).ok()?;
    // SAFETY: `job` is an open job handle. `info` is a valid, writable structure of exactly
    // the kind this information class fills, and `size` is its size. The last pointer may be
    // null.
    let ok = unsafe {
        QueryInformationJobObject(
            job.raw(),
            JobObjectBasicAccountingInformation,
            (&raw mut info).cast::<c_void>(),
            size,
            ptr::null_mut(),
        )
    };
    (ok != 0).then_some(info.ActiveProcesses)
}

fn last_error() -> u32 {
    // SAFETY: reads the calling thread's last error code. No argument, no pointer.
    unsafe { GetLastError() }
}

/// The text as UTF-16 with the ending NUL. `None` when the text itself holds a NUL.
fn wide(text: &str) -> Option<Vec<u16>> {
    if text.contains('\0') {
        return None;
    }
    Some(text.encode_utf16().chain(std::iter::once(0)).collect())
}

/// Starts `program` (an absolute path to an `.exe`, checked by the caller) with `args`, with
/// the rights this process has and no more, and with its windows shown.
///
/// The program is put into a new job before its first instruction runs, so that a copy it
/// makes of itself and starts is seen by [`Started::poll`] too.
///
/// When Windows answers that the program needs more rights (error 740) and
/// `shell_retry_for_rights` is true, the program is started once more through the shell with
/// the plain "open" action. The program then asks for the rights itself, and the system's own
/// prompt appears. This function never asks for more rights on its own account: it never uses
/// the "runas" action.
///
/// Starting a program changes the system, so this takes the permit like every changing
/// function, and answers `NoPermit` for any permit that is not one for real folders.
pub fn start(
    permit: &MutationPermit,
    program: &str,
    args: &[String],
    shell_retry_for_rights: bool,
) -> Result<Started, StartError> {
    if permit.scope() != PermitScope::RealRoots {
        return Err(StartError::NoPermit);
    }
    let program_w = wide(program).ok_or(StartError::BadInput)?;
    let line = cmdline::command_line(program, args).map_err(|_| StartError::BadInput)?;
    let mut line_w = wide(&line).ok_or(StartError::BadInput)?;
    let startup = STARTUPINFOW {
        cb: u32::try_from(size_of::<STARTUPINFOW>()).map_err(|_| StartError::BadInput)?,
        ..Default::default()
    };
    let mut info = PROCESS_INFORMATION::default();
    // SAFETY: `program_w` and `line_w` are NUL-ended UTF-16 buffers that live past the call,
    // and `line_w` is writable, as this function demands. `startup` has its size set and is
    // otherwise zero, which is its documented default. `info` is a valid place for the
    // result. The null pointers mean "default security", "this process's environment" and
    // "this process's folder". No handle is inherited.
    let created = unsafe {
        CreateProcessW(
            program_w.as_ptr(),
            line_w.as_mut_ptr(),
            ptr::null(),
            ptr::null(),
            0,
            CREATE_SUSPENDED | CREATE_UNICODE_ENVIRONMENT,
            ptr::null(),
            ptr::null(),
            &raw const startup,
            &raw mut info,
        )
    };
    if created == 0 {
        return match last_error() {
            ERROR_ELEVATION_REQUIRED if shell_retry_for_rights => shell_open(&program_w, args),
            ERROR_ELEVATION_REQUIRED => Err(StartError::NeedsMoreRights),
            code => Err(start_error(code)),
        };
    }
    let process = Handle::new(info.hProcess);
    let thread = Handle::new(info.hThread);
    let (Some(process), Some(thread)) = (process, thread) else {
        return Err(StartError::Os(0));
    };
    let job = new_job_with(&process);
    // SAFETY: `thread` is the open handle of the new program's first thread, which was
    // created suspended and has not run yet.
    let resumed = unsafe { ResumeThread(thread.raw()) };
    if resumed == u32::MAX {
        let code = last_error();
        // The program has not run one instruction, so ending it here interrupts nothing.
        // SAFETY: `process` is the open handle of the program created above.
        unsafe { TerminateProcess(process.raw(), 1) };
        return Err(StartError::Os(code));
    }
    Ok(Started {
        process: Some(process),
        job,
        exit_code: None,
        process_ended: false,
    })
}

/// A new job with `process` in it. `None` when Windows refuses either step: the program then
/// runs without a job and only itself is watched.
fn new_job_with(process: &Handle) -> Option<Handle> {
    // SAFETY: both pointers may be null: default security and no name.
    let job = Handle::new(unsafe { CreateJobObjectW(ptr::null(), ptr::null()) })?;
    // SAFETY: `job` and `process` are open handles owned by the caller and by this function.
    let assigned = unsafe { AssignProcessToJobObject(job.raw(), process.raw()) };
    (assigned != 0).then_some(job)
}

fn start_error(code: u32) -> StartError {
    match code {
        ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND => StartError::NotFound,
        ERROR_ACCESS_DENIED => StartError::AccessDenied,
        ERROR_CANCELLED => StartError::Refused,
        other => StartError::Os(other),
    }
}

/// Starts the program through the shell with the "open" action, the same as a double click.
fn shell_open(program_w: &[u16], args: &[String]) -> Result<Started, StartError> {
    let parameters = cmdline::arguments(args).map_err(|_| StartError::BadInput)?;
    let parameters_w = wide(&parameters).ok_or(StartError::BadInput)?;
    let verb_w: Vec<u16> = "open".encode_utf16().chain(std::iter::once(0)).collect();
    let mut info = SHELLEXECUTEINFOW {
        cbSize: u32::try_from(size_of::<SHELLEXECUTEINFOW>()).map_err(|_| StartError::BadInput)?,
        fMask: SEE_MASK_NOCLOSEPROCESS | SEE_MASK_NOASYNC | SEE_MASK_FLAG_NO_UI,
        lpVerb: verb_w.as_ptr(),
        lpFile: program_w.as_ptr(),
        lpParameters: parameters_w.as_ptr(),
        nShow: SW_SHOWNORMAL,
        ..Default::default()
    };
    // The shell may use COM. It is set up for this call and taken down again, unless this
    // thread already had it in another mode: then it is left as it was.
    // SAFETY: the first argument must be null. The flags are valid for this function.
    let com = unsafe {
        CoInitializeEx(
            ptr::null(),
            (COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE) as u32,
        )
    };
    // SAFETY: `info` has its size set, and every pointer in it is null or a NUL-ended UTF-16
    // buffer that lives past the call.
    let ok = unsafe { ShellExecuteExW(&raw mut info) };
    let code = if ok == 0 { last_error() } else { 0 };
    if com >= 0 {
        // SAFETY: pairs with the successful `CoInitializeEx` above, on the same thread.
        unsafe { CoUninitialize() };
    }
    if ok == 0 {
        return Err(start_error(code));
    }
    Ok(Started {
        process: Handle::new(info.hProcess),
        job: None,
        exit_code: None,
        process_ended: false,
    })
}

/// The system folder of this Windows (usually `C:\Windows\System32`), asked from Windows and
/// not read from an environment variable, which any program can set.
pub fn system_directory() -> Option<String> {
    let mut buffer = [0u16; 260];
    let size = u32::try_from(buffer.len()).ok()?;
    // SAFETY: `buffer` is writable and `size` is its length in UTF-16 units.
    let written = unsafe { GetSystemDirectoryW(buffer.as_mut_ptr(), size) };
    let written = usize::try_from(written).ok()?;
    if written == 0 || written >= buffer.len() {
        return None;
    }
    String::from_utf16(&buffer[..written]).ok()
}

/// Whether this process runs with administrator rights (an elevated token). `None` when
/// Windows would not say: the caller treats that as yes.
///
/// A program started by this process gets the same rights. So while this is true, nothing a
/// program without administrator rights could have written may be started.
pub fn is_elevated() -> Option<bool> {
    // SAFETY: no argument. The answer is a pseudo handle that stands for this process and
    // must not be closed.
    let process = unsafe { GetCurrentProcess() };
    let mut raw: HANDLE = ptr::null_mut();
    // SAFETY: `process` is the pseudo handle of this process, and `raw` is a valid place for
    // one handle, alive for the whole call.
    let opened = unsafe { OpenProcessToken(process, TOKEN_QUERY, &raw mut raw) };
    if opened == 0 {
        return None;
    }
    let token = Handle::new(raw)?;
    let mut elevation = TOKEN_ELEVATION::default();
    let size = u32::try_from(size_of::<TOKEN_ELEVATION>()).ok()?;
    let mut written = 0u32;
    // SAFETY: `token` is an open token handle with the right to be asked. `elevation` is a
    // valid, writable structure of exactly the kind this information class fills, `size` is
    // its size, and `written` is a valid place for one `u32`.
    let ok = unsafe {
        GetTokenInformation(
            token.raw(),
            TokenElevation,
            (&raw mut elevation).cast::<c_void>(),
            size,
            &raw mut written,
        )
    };
    (ok != 0).then_some(elevation.TokenIsElevated != 0)
}

/// What `GetDriveTypeW` answers for a drive that stands for a network share.
const DRIVE_REMOTE: u32 = 4;

/// Whether the drive of an absolute path (`X:\...`) stands for a network share. False for a
/// text that does not start with a drive letter: this function only reads, and the start of
/// a program checks its path by itself.
pub fn drive_is_remote(path: &str) -> bool {
    let bytes = path.as_bytes();
    if bytes.len() < 3 || !bytes[0].is_ascii_alphabetic() || bytes[1] != b':' || bytes[2] != b'\\' {
        return false;
    }
    let Some(root) = wide(&path[..3]) else {
        return false;
    };
    // SAFETY: `root` is a NUL-ended UTF-16 buffer that lives past the call. The function only
    // reads it.
    let kind = unsafe { GetDriveTypeW(root.as_ptr()) };
    kind == DRIVE_REMOTE
}

/// One instance of a product in the records of Windows Installer: for whom it is installed.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum MsiContext {
    /// For one user, installed with the rights of the system (through an administrator's
    /// policy).
    UserManaged,
    /// For one user, installed with that user's own rights.
    UserUnmanaged,
    /// For all users of the machine.
    Machine,
}

/// More instances than one product can have for the machine and one user. A longer answer is
/// not believed.
const MSI_MOST_INSTANCES: u32 = 8;

/// Asks Windows Installer where it has the product `product_code` (a GUID in braces, checked
/// by the caller): every instance for the machine and for the user this process runs as.
/// Other users are not asked about, which would need administrator rights.
///
/// An empty list is an answer: Windows Installer has no such product for the machine or for
/// this user. `Err` holds the error code of Windows Installer: it could not say.
///
/// This only reads. It is the documented way to learn the installation context
/// (`MsiEnumProductsEx`, "Determining Installation Context" in Microsoft's documentation).
pub fn msi_contexts(product_code: &str) -> Result<Vec<MsiContext>, u32> {
    let code_w = wide(product_code).ok_or(ERROR_INVALID_PARAMETER)?;
    let mut found = Vec::new();
    for index in 0..MSI_MOST_INSTANCES {
        let mut context: MSIINSTALLCONTEXT = 0;
        // SAFETY: `code_w` is a NUL-ended UTF-16 buffer that lives past the call and is only
        // read. The null user means "the user of this process", as documented. `context` is
        // a valid place for one value. The three other outputs are optional and may be null,
        // the last two only together, which they are.
        let status = unsafe {
            MsiEnumProductsExW(
                code_w.as_ptr(),
                ptr::null(),
                MSIINSTALLCONTEXT_ALL as u32,
                index,
                ptr::null_mut(),
                &raw mut context,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        };
        match status {
            ERROR_SUCCESS => found.push(match context {
                MSIINSTALLCONTEXT_USERMANAGED => MsiContext::UserManaged,
                MSIINSTALLCONTEXT_USERUNMANAGED => MsiContext::UserUnmanaged,
                MSIINSTALLCONTEXT_MACHINE => MsiContext::Machine,
                // A context this code does not know is no answer.
                _ => return Err(ERROR_BAD_CONFIGURATION),
            }),
            // The end of the list. For a product it does not have at all, Windows Installer
            // answers one of these two at the first step.
            ERROR_NO_MORE_ITEMS | ERROR_UNKNOWN_PRODUCT => return Ok(found),
            other => return Err(other),
        }
    }
    Err(ERROR_MORE_DATA)
}

#[cfg(test)]
mod tests {
    use super::*;
    use spidercleaner_core::{BuildSafety, RELEASE_IDENTIFIER};
    use std::time::{Duration, Instant};

    /// These tests are a release build under the released identifier, so they get the permit.
    fn permit() -> MutationPermit {
        BuildSafety::current(RELEASE_IDENTIFIER)
            .real_roots_permit()
            .expect("a release build with the released identifier")
    }

    #[test]
    fn a_permit_for_a_sandbox_starts_nothing() {
        let sandbox = BuildSafety::current(RELEASE_IDENTIFIER).sandbox_permit();
        let dir =
            std::env::temp_dir().join(format!("spidercleaner-winsys-np-{}", std::process::id()));
        let marker = dir.join("ran.txt");
        let script = format!("mkdir {} & echo ran>{}", dir.display(), marker.display());
        assert_eq!(
            start(
                &sandbox,
                &system_program("cmd.exe"),
                &strings(&["/d", "/c", &script]),
                true
            )
            .unwrap_err(),
            StartError::NoPermit
        );
        std::thread::sleep(Duration::from_millis(500));
        assert!(!dir.exists(), "the program ran without a permit");
    }

    #[test]
    fn the_rights_of_this_process_and_the_kind_of_a_drive_can_be_asked() {
        let elevated = is_elevated().expect("Windows says whether this process is elevated");
        println!("this process is elevated: {elevated}");
        let system = system_directory().unwrap();
        assert!(!drive_is_remote(&system), "{system}");
        for no_drive in ["", "C:", "relative\\path", "\\\\server\\share\\x.exe"] {
            assert!(!drive_is_remote(no_drive), "{no_drive}");
        }
    }

    /// Reads only. A product code nobody has is an empty answer, not an error, and a text that
    /// is no product code is an error, not an empty answer.
    #[test]
    fn windows_installer_has_no_instance_of_a_product_code_nobody_installed() {
        assert_eq!(
            msi_contexts("{5C1DE7C1-EA5E-4E57-9A11-00000000FFFF}"),
            Ok(Vec::new())
        );
        assert!(msi_contexts("not a product code").is_err());
        assert!(msi_contexts("a text with\0a NUL in it").is_err());
    }

    fn system_program(name: &str) -> String {
        format!("{}\\{name}", system_directory().unwrap())
    }

    fn strings(args: &[&str]) -> Vec<String> {
        args.iter().map(|a| (*a).to_owned()).collect()
    }

    fn wait(started: &mut Started, limit: Duration) -> Option<Progress> {
        let begin = Instant::now();
        loop {
            let progress = started.poll();
            if progress != Progress::Running {
                return Some(progress);
            }
            if begin.elapsed() > limit {
                return None;
            }
            std::thread::sleep(Duration::from_millis(50));
        }
    }

    #[test]
    fn the_system_folder_is_an_absolute_path_that_holds_msiexec() {
        let dir = system_directory().unwrap();
        assert!(dir.as_bytes()[1] == b':' && dir.contains('\\'), "{dir}");
        assert!(std::path::Path::new(&system_program("msiexec.exe")).is_file());
    }

    // The tests below start harmless programs of Windows that show no window and change
    // nothing: `cmd.exe /c exit N`, `ping`, `where`.

    #[test]
    fn a_program_is_started_and_its_exit_code_is_reported() {
        let mut started = start(
            &permit(),
            &system_program("cmd.exe"),
            &strings(&["/c", "exit 7"]),
            false,
        )
        .expect("cmd.exe starts");
        assert!(started.sees_children());
        assert_eq!(
            wait(&mut started, Duration::from_secs(30)),
            Some(Progress::Ended { exit_code: Some(7) })
        );
        // Asking again gives the same answer.
        assert_eq!(started.poll(), Progress::Ended { exit_code: Some(7) });
    }

    #[test]
    fn a_program_that_the_first_one_starts_is_waited_for() {
        // `cmd /c start "" /b ping -n 4 127.0.0.1` ends at once and leaves `ping` running for
        // about three seconds. The job still holds it.
        let ping = system_program("ping.exe");
        let args = strings(&["/c", "start", "", "/b", &ping, "-n", "4", "127.0.0.1"]);
        let begin = Instant::now();
        let mut started =
            start(&permit(), &system_program("cmd.exe"), &args, false).expect("cmd.exe starts");
        let mut saw_running_after_first_ended = false;
        let end = loop {
            match started.poll() {
                Progress::Running => {
                    if started.process_ended {
                        saw_running_after_first_ended = true;
                    }
                }
                ended => break ended,
            }
            assert!(begin.elapsed() < Duration::from_secs(60), "never ended");
            std::thread::sleep(Duration::from_millis(50));
        };
        assert!(saw_running_after_first_ended, "the child was not seen");
        assert!(begin.elapsed() >= Duration::from_secs(2), "ended too early");
        assert!(matches!(end, Progress::Ended { exit_code: Some(_) }));
    }

    #[test]
    fn separate_arguments_arrive_as_they_were_written() {
        // `where.exe /Q <folder>:<name>` ends with 0 only when it got both arguments whole and
        // the one file is there.
        let target = system_program("msiexec.exe");
        let pattern = format!("{}:msiexec.exe", system_directory().unwrap());
        let mut started = start(
            &permit(),
            &system_program("where.exe"),
            &strings(&["/Q", &pattern]),
            false,
        )
        .expect("where.exe starts");
        assert_eq!(
            wait(&mut started, Duration::from_secs(30)),
            Some(Progress::Ended { exit_code: Some(0) }),
            "{target}"
        );
    }

    #[test]
    fn a_missing_program_and_bad_input_are_told_apart() {
        assert_eq!(
            start(
                &permit(),
                "C:\\spidercleaner-test-no-such-folder\\x.exe",
                &[],
                false
            )
            .unwrap_err(),
            StartError::NotFound
        );
        assert_eq!(
            start(&permit(), "C:\\a\0.exe", &[], false).unwrap_err(),
            StartError::BadInput
        );
        assert_eq!(
            start(&permit(), "C:\\a\".exe", &[], false).unwrap_err(),
            StartError::BadInput
        );
        assert_eq!(
            start(
                &permit(),
                &system_program("cmd.exe"),
                &strings(&["a\0b"]),
                false
            )
            .unwrap_err(),
            StartError::BadInput
        );
    }

    #[test]
    fn dropping_the_handle_does_not_stop_the_program() {
        // The started `ping` writes nothing and ends by itself after about two seconds. If the
        // job ended its programs when it is closed, the marker below could not be seen: the
        // second command of `cmd` would never run. (The temporary folder of the test machine
        // has no space in its path, so the script needs no quotes of its own.)
        let dir = std::env::temp_dir().join(format!("spidercleaner-winsys-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let marker = dir.join("done.txt");
        let script = format!(
            "{} -n 3 127.0.0.1 >nul & echo done>{}",
            system_program("ping.exe"),
            marker.display()
        );
        let started = start(
            &permit(),
            &system_program("cmd.exe"),
            &strings(&["/d", "/c", &script]),
            false,
        )
        .expect("cmd.exe starts");
        drop(started);
        let begin = Instant::now();
        while !marker.exists() {
            assert!(
                begin.elapsed() < Duration::from_secs(60),
                "the program was stopped with its handle"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
        // Give `cmd` a moment to close the file, then take the folder away.
        std::thread::sleep(Duration::from_millis(300));
        let _ = std::fs::remove_file(&marker);
        let _ = std::fs::remove_dir(&dir);
    }
}
