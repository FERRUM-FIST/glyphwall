//! What else the machine is busy with: the program in front, and sound from other programs.

use windows::core::Interface;
use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator, MMDeviceEnumerator,
};
use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CLSCTX_ALL, COINIT_APARTMENTTHREADED};
use windows_sys::Win32::Foundation::CloseHandle;
use windows_sys::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_QUERY_LIMITED_INFORMATION,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{GetForegroundWindow, GetWindowThreadProcessId};

/// Quieter than this is silence.
const AUDIBLE: f32 = 0.001;

/// The file name of the program whose window is in front, such as `game.exe`.
pub fn foreground_program() -> Option<String> {
    let mut pid = 0;
    // SAFETY: plain calls; a null window is answered with no process.
    unsafe { GetWindowThreadProcessId(GetForegroundWindow(), &mut pid) };
    program_of(pid)
}

fn program_of(pid: u32) -> Option<String> {
    let mut path = [0u16; 1024];
    let mut length = path.len() as u32;
    // SAFETY: the handle is closed again, and the buffer is as long as said.
    let found = unsafe {
        let process = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if process.is_null() {
            return None;
        }
        let found = QueryFullProcessImageNameW(process, 0, path.as_mut_ptr(), &mut length);
        CloseHandle(process);
        found
    };
    let path = String::from_utf16_lossy(&path[..length as usize]);
    (found != 0).then(|| path.rsplit('\\').next().unwrap_or_default().to_owned())
}

/// Whether a program other than those in `own` can be heard on the default output right now.
pub fn others_playing(own: &[u32]) -> bool {
    listen(own).unwrap_or(false)
}

fn listen(own: &[u32]) -> windows::core::Result<bool> {
    // SAFETY: COM calls on interfaces that live until the end of the block. Initialising again, or
    // in another mode than before, only returns a status that can be ignored.
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let devices: IMMDeviceEnumerator = CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)?;
        let device = devices.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let manager: IAudioSessionManager2 = device.Activate(CLSCTX_ALL, None)?;
        let sessions = manager.GetSessionEnumerator()?;
        for i in 0..sessions.GetCount()? {
            let session = sessions.GetSession(i)?;
            // The session of the system's own sounds has no single process.
            let pid = session.cast::<IAudioSessionControl2>()?.GetProcessId().unwrap_or(0);
            if !own.contains(&pid) && session.cast::<IAudioMeterInformation>()?.GetPeakValue()? > AUDIBLE {
                return Ok(true);
            }
        }
    }
    Ok(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_a_running_program_and_survives_without_sound() {
        let own = program_of(std::process::id()).expect("this very process");
        assert!(own.to_ascii_lowercase().ends_with(".exe"), "{own}");
        assert_eq!(program_of(0), None);
        // Whatever the answer, asking must not fail or hang, twice over.
        let _ = (others_playing(&[]), others_playing(&[std::process::id()]));
    }
}
