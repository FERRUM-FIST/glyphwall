//! Process-level services: single instance, telemetry, efficiency mode and the crash guard.

use crate::wide;
use std::os::windows::process::CommandExt;
use std::process::{Child, Command};
use std::ptr::null;
use std::{env, io};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, SetHandleInformation, ERROR_ALREADY_EXISTS, HANDLE, HANDLE_FLAG_INHERIT,
};
use windows_sys::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
use windows_sys::Win32::System::ProcessStatus::{
    K32EmptyWorkingSet, K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS_EX,
};
use windows_sys::Win32::System::Threading::*;

/// Holds the per-session daemon mutex for as long as it lives.
pub struct SingleInstance(HANDLE);

impl SingleInstance {
    /// `None` when another daemon already runs in this session.
    pub fn acquire(name: &str) -> Option<Self> {
        let name = wide(format!("Local\\{name}"));
        // SAFETY: `name` is NUL-terminated; the handle is closed on drop.
        unsafe {
            let handle = CreateMutexW(null(), 0, name.as_ptr());
            if handle.is_null() {
                return None;
            }
            let this = Self(handle);
            (GetLastError() != ERROR_ALREADY_EXISTS).then_some(this)
        }
    }
}

impl Drop for SingleInstance {
    fn drop(&mut self) {
        // SAFETY: closing our own handle once.
        unsafe { CloseHandle(self.0) };
    }
}

/// The SHA-256 of `data` as 64 lower-case hex digits, computed by Windows.
pub fn sha256(data: &[u8]) -> io::Result<String> {
    let length = u32::try_from(data.len()).map_err(|_| io::Error::other("too large to check"))?;
    let mut sum = [0u8; 32];
    // SAFETY: the ready-made SHA-256 provider; both buffers are passed with their lengths.
    let status = unsafe {
        BCryptHash(BCRYPT_SHA256_ALG_HANDLE, null(), 0, data.as_ptr(), length, sum.as_mut_ptr(), 32)
    };
    if status != 0 {
        return Err(io::Error::other(format!("Windows could not check the file ({status:#x})")));
    }
    Ok(sum.iter().map(|b| format!("{b:02x}")).collect())
}

#[derive(Clone, Copy, Debug, Default)]
pub struct MemoryUsage {
    pub working_set: u64,
    pub private_bytes: u64,
}

pub fn memory_usage() -> MemoryUsage {
    // SAFETY: the structure size is passed along and the EX layout extends the base one.
    unsafe {
        let mut c: PROCESS_MEMORY_COUNTERS_EX = std::mem::zeroed();
        c.cb = size_of::<PROCESS_MEMORY_COUNTERS_EX>() as u32;
        K32GetProcessMemoryInfo(GetCurrentProcess(), (&raw mut c).cast(), c.cb);
        MemoryUsage { working_set: c.WorkingSetSize as u64, private_bytes: c.PrivateUsage as u64 }
    }
}

/// Hands idle pages back to Windows. Called when rendering stops for a while.
pub fn trim_working_set() {
    // SAFETY: affects only this process.
    unsafe { K32EmptyWorkingSet(GetCurrentProcess()) };
}

/// Below-normal priority plus EcoQoS, so the wallpaper stays on efficiency cores and clocks.
pub fn enter_efficiency_mode() {
    // SAFETY: the state struct is local and its size is passed along.
    unsafe {
        let process = GetCurrentProcess();
        SetPriorityClass(process, BELOW_NORMAL_PRIORITY_CLASS);
        let state = PROCESS_POWER_THROTTLING_STATE {
            Version: PROCESS_POWER_THROTTLING_CURRENT_VERSION,
            ControlMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
            StateMask: PROCESS_POWER_THROTTLING_EXECUTION_SPEED,
        };
        SetProcessInformation(
            process,
            ProcessPowerThrottling,
            (&raw const state).cast(),
            size_of_val(&state) as u32,
        );
    }
}

/// Keeps the console or pipe of this program from being passed on to programs it starts. Otherwise
/// `glyphwall run | more` would wait until the wallpaper ends.
pub fn keep_streams() {
    use std::os::windows::io::AsRawHandle;
    let streams =
        [io::stdin().as_raw_handle(), io::stdout().as_raw_handle(), io::stderr().as_raw_handle()];
    for stream in streams.into_iter().filter(|s| !s.is_null()) {
        // SAFETY: only changes a flag; on a handle that is none it fails without effect.
        unsafe { SetHandleInformation(stream.cast(), HANDLE_FLAG_INHERIT, 0) };
    }
}

/// Starts a copy of this executable that only waits for us to die. A panic hook cannot run after
/// `TerminateProcess` or an access violation inside a driver; a second process can.
pub fn spawn_guard() -> io::Result<Child> {
    Command::new(env::current_exe()?)
        .args(["--guard", &std::process::id().to_string()])
        .creation_flags(DETACHED_PROCESS)
        .spawn()
}

/// Body of the guard process: blocks until process `pid` ends and returns whether it ended cleanly.
pub fn wait_for_exit(pid: u32) -> bool {
    enter_efficiency_mode();
    trim_working_set();
    // SAFETY: the handle is checked and closed; waiting has no other side effects.
    unsafe {
        let access = PROCESS_SYNCHRONIZE | PROCESS_QUERY_LIMITED_INFORMATION;
        let process = OpenProcess(access, 0, pid);
        if process.is_null() {
            return false;
        }
        WaitForSingleObject(process, INFINITE);
        let mut code = 1;
        GetExitCodeProcess(process, &mut code);
        CloseHandle(process);
        code == 0
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn the_checksum_is_sha_256() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(super::sha256(b"abc").unwrap(), abc);
    }
}
