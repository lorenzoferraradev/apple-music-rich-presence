use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::PCWSTR;

const DAEMON_MUTEX_NAME: &str = "Local\\AppleMusicRichPresenceSingleInstance";
const GUI_MUTEX_NAME: &str = "Local\\AppleMusicRichPresenceGuiInstance";

/// Ensures only one daemon or GUI subprocess runs per Windows user session.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    pub fn acquire_daemon() -> Result<Option<Self>, String> {
        Self::acquire_named(DAEMON_MUTEX_NAME)
    }

    pub fn acquire_gui() -> Result<Option<Self>, String> {
        Self::acquire_named(GUI_MUTEX_NAME)
    }

    fn acquire_named(name: &str) -> Result<Option<Self>, String> {
        let wide: Vec<u16> = name.encode_utf16().chain(std::iter::once(0)).collect();
        let handle = unsafe { CreateMutexW(None, false, PCWSTR(wide.as_ptr())) }
            .map_err(|err| format!("CreateMutexW failed: {err}"))?;

        if unsafe { GetLastError() } == ERROR_ALREADY_EXISTS {
            unsafe {
                let _ = CloseHandle(handle);
            }
            return Ok(None);
        }

        Ok(Some(Self { handle }))
    }
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        unsafe {
            let _ = CloseHandle(self.handle);
        }
    }
}
