use super::path_entry::path_has_entry;
use miette::{IntoDiagnostic, Result, miette};
use std::io;
use std::os::windows::ffi::OsStrExt;
use std::path::PathBuf;
use std::ptr;
use tracing::debug;
use windows_sys::Win32::Foundation::{
    ERROR_FILE_NOT_FOUND, ERROR_MORE_DATA, ERROR_SUCCESS, ERROR_UNSUPPORTED_TYPE,
};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_EXPAND_SZ, REG_VALUE_TYPE, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ,
    RRF_RT_REG_SZ, RegGetValueW, RegSetKeyValueW,
};

pub(crate) fn do_add_to_path(dirs: Vec<PathBuf>) -> Result<bool> {
    let (current_path, value_type) = get_path_var()?;

    // Only decoded to compare entries, the value that's written back keeps
    // the current entries as-is
    let current_path_lossy = String::from_utf16_lossy(&current_path);

    let dirs: Vec<Vec<u16>> = dirs
        .iter()
        .filter(|dir| !path_has_entry(&current_path_lossy, &dir.to_string_lossy()))
        .map(|dir| dir.as_os_str().encode_wide().collect::<Vec<u16>>())
        .collect();

    let new_path = dirs
        .iter()
        .chain([&current_path])
        .fold(vec![], |acc, path| path_join(&acc, path));

    if current_path == new_path {
        debug!("System PATH already contains the new entries, leaving it untouched");
        Ok(false)
    } else {
        debug!("Updating system PATH");
        set_path_var(&new_path, value_type)?;
        broadcast_environment_change();
        Ok(true)
    }
}

/// Encode a string as a null-terminated UTF-16 string.
fn to_wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

/// Return the value of the user's `PATH` in `HKEY_CURRENT_USER\Environment`,
/// and its type (whether it expands variables), which is kept when writing it.
fn get_path_var() -> Result<(Vec<u16>, REG_VALUE_TYPE)> {
    let key = to_wide("Environment");
    let name = to_wide("PATH");
    let mut value_type = 0;
    let mut buffer: Vec<u16> = vec![];

    loop {
        let mut size = (buffer.len() * 2) as u32;

        // Variables aren't expanded, so that they're written back as-is.
        // Without a buffer, this only returns the size of the value.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND,
                &mut value_type,
                if buffer.is_empty() {
                    ptr::null_mut()
                } else {
                    buffer.as_mut_ptr().cast()
                },
                &mut size,
            )
        };

        match code {
            ERROR_SUCCESS if !buffer.is_empty() => {
                buffer.truncate(size as usize / 2);

                while buffer.last() == Some(&0) {
                    buffer.pop();
                }

                return Ok((buffer, value_type));
            }
            // The size was returned, or the value grew since, so try again
            // with room for it and its null terminator
            ERROR_SUCCESS | ERROR_MORE_DATA => {
                buffer.resize((size as usize).div_ceil(2) + 1, 0);
            }
            ERROR_FILE_NOT_FOUND => {
                return Ok((vec![], REG_EXPAND_SZ));
            }
            ERROR_UNSUPPORTED_TYPE => {
                return Err(miette!(
                    "The registry key `HKEY_CURRENT_USER\\Environment\\PATH` is not a string"
                ));
            }
            code => {
                return Err(io::Error::from_raw_os_error(code as i32)).into_diagnostic();
            }
        }
    }
}

fn set_path_var(new_path: &[u16], value_type: REG_VALUE_TYPE) -> Result<()> {
    if new_path.is_empty() {
        return Err(miette!(
            "New system path is empty, this shouldn't be possible!"
        ));
    }

    let key = to_wide("Environment");
    let name = to_wide("PATH");
    let data = new_path.iter().copied().chain([0]).collect::<Vec<u16>>();

    let code = unsafe {
        RegSetKeyValueW(
            HKEY_CURRENT_USER,
            key.as_ptr(),
            name.as_ptr(),
            value_type,
            data.as_ptr().cast(),
            (data.len() * 2) as u32,
        )
    };

    if code == ERROR_SUCCESS {
        Ok(())
    } else {
        Err(io::Error::from_raw_os_error(code as i32)).into_diagnostic()
    }
}

/// Notify other programs that the user's environment changed, so that
/// Explorer passes the new `PATH` to the terminals it starts, instead of
/// the previous one until signing out.
fn broadcast_environment_change() {
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
    };

    let area = to_wide("Environment");
    let mut result = 0;

    // Hung windows are skipped, and others have up to 5 seconds each to
    // respond, like rustup does
    let sent = unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            area.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            5000,
            &mut result,
        )
    };

    if sent == 0 {
        debug!(
            "Failed to notify other programs of the PATH change: {}",
            io::Error::last_os_error()
        );
    }
}

fn path_join(left: &[u16], right: &[u16]) -> Vec<u16> {
    if left.is_empty() {
        right.to_owned()
    } else if right.is_empty() {
        left.to_owned()
    } else {
        let sep = b';' as u16;
        [left, right].join(&sep)
    }
}
