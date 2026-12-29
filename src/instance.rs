use windows::Win32::Foundation::{CloseHandle, ERROR_ALREADY_EXISTS, GetLastError, HANDLE};
use windows::Win32::System::Threading::CreateMutexW;
use windows::core::PCWSTR;

const MUTEX_NAME: &str = "Local\\AppleMusicRichPresenceSingleInstance";

/// Ensures only one tray instance of the application runs per Windows user session.
pub struct SingleInstanceGuard {
    handle: HANDLE,
}

impl SingleInstanceGuard {
    /// Attempts to acquire the named mutex.
    ///
    /// Returns `Ok(Some(guard))` if this process is the sole instance,
    /// or `Ok(None)` if another instance is already running.
    pub fn acquire() -> Result<Option<Self>, String> {
        let wide: Vec<u16> = MUTEX_NAME.encode_utf16().chain(std::iter::once(0)).collect();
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
