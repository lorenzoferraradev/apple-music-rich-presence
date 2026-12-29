use std::env;
use std::error::Error;
use std::fmt;
use std::io;
use std::path::Path;

use windows::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows::Win32::System::Registry::{
    HKEY, HKEY_CURRENT_USER, KEY_READ, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ,
    RegCloseKey, RegCreateKeyExW, RegDeleteValueW, RegOpenKeyExW, RegQueryValueExW, RegSetValueExW,
};
use windows::core::PCWSTR;

const RUN_SUBKEY: &str = "Software\\Microsoft\\Windows\\CurrentVersion\\Run";
const VALUE_NAME: &str = "AppleMusicRichPresence";

#[derive(Debug)]
pub enum AutoStartError {
    CurrentExe(io::Error),
    Registry(String),
}

impl fmt::Display for AutoStartError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            AutoStartError::CurrentExe(err) => {
                write!(f, "failed to determine current executable path: {err}")
            }
            AutoStartError::Registry(msg) => write!(f, "Windows Registry error: {msg}"),
        }
    }
}

impl Error for AutoStartError {
    fn source(&self) -> Option<&(dyn Error + 'static)> {
        match self {
            AutoStartError::CurrentExe(err) => Some(err),
            AutoStartError::Registry(_) => None,
        }
    }
}

/// Returns `true` if the app is registered to start automatically for the current user.
pub fn is_enabled() -> bool {
    let subkey = to_wide_null(RUN_SUBKEY);
    let value_name = to_wide_null(VALUE_NAME);
    let mut hkey = HKEY::default();

    let open_status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_READ,
            &mut hkey,
        )
    };
    if open_status != ERROR_SUCCESS {
        return false;
    }

    let mut data_size: u32 = 0;
    let query_status = unsafe {
        RegQueryValueExW(
            hkey,
            PCWSTR(value_name.as_ptr()),
            None,
            None,
            None,
            Some(&mut data_size),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    query_status == ERROR_SUCCESS && data_size > 2
}

/// Enables automatic startup on Windows login under `HKCU\...\Run`.
pub fn enable() -> Result<(), AutoStartError> {
    let exe_path = env::current_exe().map_err(AutoStartError::CurrentExe)?;
    let command = format_run_value(&exe_path);
    let subkey = to_wide_null(RUN_SUBKEY);
    let value_name = to_wide_null(VALUE_NAME);
    let wide_data = to_wide_null(&command);
    let bytes: Vec<u8> = wide_data.iter().flat_map(|u| u.to_le_bytes()).collect();

    let mut hkey = HKEY::default();
    let create_status = unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut hkey,
            None,
        )
    };
    if create_status != ERROR_SUCCESS {
        return Err(AutoStartError::Registry(format!(
            "RegCreateKeyExW failed with code {}",
            create_status.0
        )));
    }

    let set_status = unsafe {
        RegSetValueExW(
            hkey,
            PCWSTR(value_name.as_ptr()),
            Some(0),
            REG_SZ,
            Some(&bytes),
        )
    };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    if set_status != ERROR_SUCCESS {
        return Err(AutoStartError::Registry(format!(
            "RegSetValueExW failed with code {}",
            set_status.0
        )));
    }

    Ok(())
}

/// Disables automatic startup on Windows login.
pub fn disable() -> Result<(), AutoStartError> {
    let subkey = to_wide_null(RUN_SUBKEY);
    let value_name = to_wide_null(VALUE_NAME);
    let mut hkey = HKEY::default();

    let open_status = unsafe {
        RegOpenKeyExW(
            HKEY_CURRENT_USER,
            PCWSTR(subkey.as_ptr()),
            Some(0),
            KEY_SET_VALUE,
            &mut hkey,
        )
    };
    if open_status == ERROR_FILE_NOT_FOUND {
        return Ok(());
    }
    if open_status != ERROR_SUCCESS {
        return Err(AutoStartError::Registry(format!(
            "RegOpenKeyExW failed with code {}",
            open_status.0
        )));
    }

    let delete_status = unsafe { RegDeleteValueW(hkey, PCWSTR(value_name.as_ptr())) };
    unsafe {
        let _ = RegCloseKey(hkey);
    }

    if delete_status == ERROR_SUCCESS || delete_status == ERROR_FILE_NOT_FOUND {
        Ok(())
    } else {
        Err(AutoStartError::Registry(format!(
            "RegDeleteValueW failed with code {}",
            delete_status.0
        )))
    }
}

pub fn set_enabled(enabled: bool) -> Result<(), AutoStartError> {
    if enabled { enable() } else { disable() }
}

fn format_run_value(exe_path: &Path) -> String {
    format!("\"{}\"", exe_path.display())
}

fn to_wide_null(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    #[test]
    fn formats_quoted_exe_path_with_spaces() {
        let path = PathBuf::from(r"C:\Program Files\Apple Music RPC\apple-music-rich-presence.exe");
        assert_eq!(
            format_run_value(&path),
            r#""C:\Program Files\Apple Music RPC\apple-music-rich-presence.exe""#
        );
    }

    #[test]
    fn encodes_utf16_null_terminated_string() {
        let encoded = to_wide_null("AM");
        assert_eq!(encoded, vec![b'A' as u16, b'M' as u16, 0]);
    }
}
