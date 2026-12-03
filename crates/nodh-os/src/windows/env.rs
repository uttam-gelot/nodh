//! The user `PATH` in the registry (`HKCU\Environment\Path`).

use std::io;
use windows_sys::Win32::Foundation::{ERROR_FILE_NOT_FOUND, ERROR_SUCCESS};
use windows_sys::Win32::System::Registry::{
    HKEY_CURRENT_USER, REG_EXPAND_SZ, RRF_NOEXPAND, RRF_RT_REG_EXPAND_SZ, RRF_RT_REG_SZ,
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    HWND_BROADCAST, SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_SETTINGCHANGE,
};

fn w(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(std::iter::once(0)).collect()
}

fn os_error(code: u32) -> io::Error {
    io::Error::from_raw_os_error(i32::try_from(code).unwrap_or(i32::MAX))
}

/// The stored value, unexpanded.
pub fn user_path() -> io::Result<Option<String>> {
    let (key, name) = (w("Environment"), w("Path"));
    let flags = RRF_RT_REG_SZ | RRF_RT_REG_EXPAND_SZ | RRF_NOEXPAND;
    loop {
        let mut bytes = 0u32;
        // SAFETY: the strings are NUL-terminated; a null buffer asks for the size only.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                flags,
                std::ptr::null_mut(),
                std::ptr::null_mut(),
                &raw mut bytes,
            )
        };
        if code == ERROR_FILE_NOT_FOUND {
            return Ok(None);
        }
        if code != ERROR_SUCCESS {
            return Err(os_error(code));
        }
        let mut buf = vec![0u16; (bytes as usize).div_ceil(2)];
        let mut got = bytes;
        // SAFETY: `buf` holds `bytes` bytes, the size the call above reported.
        let code = unsafe {
            RegGetValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                flags,
                std::ptr::null_mut(),
                buf.as_mut_ptr().cast(),
                &raw mut got,
            )
        };
        if code == windows_sys::Win32::Foundation::ERROR_MORE_DATA {
            // The value grew between the two calls.
            continue;
        }
        if code != ERROR_SUCCESS {
            return Err(os_error(code));
        }
        let end = buf.iter().position(|&c| c == 0).unwrap_or(buf.len());
        return Ok(Some(String::from_utf16_lossy(&buf[..end])));
    }
}

/// Stores `value` as `REG_EXPAND_SZ`, the type Windows itself gives the user `PATH`,
/// so `%USERPROFILE%` entries keep working. Then tells running programs.
pub fn set_user_path(value: &str) -> io::Result<()> {
    let (key, name) = (w("Environment"), w("Path"));
    let code = if value.is_empty() {
        // SAFETY: the strings are NUL-terminated.
        let code = unsafe { RegDeleteKeyValueW(HKEY_CURRENT_USER, key.as_ptr(), name.as_ptr()) };
        if code == ERROR_FILE_NOT_FOUND {
            ERROR_SUCCESS
        } else {
            code
        }
    } else {
        let data = w(value);
        let bytes = u32::try_from(data.len() * 2)
            .map_err(|_| io::Error::new(io::ErrorKind::InvalidInput, "PATH is too long"))?;
        // SAFETY: `data` is `bytes` long and NUL-terminated, as REG_EXPAND_SZ needs.
        unsafe {
            RegSetKeyValueW(
                HKEY_CURRENT_USER,
                key.as_ptr(),
                name.as_ptr(),
                REG_EXPAND_SZ,
                data.as_ptr().cast(),
                bytes,
            )
        }
    };
    if code != ERROR_SUCCESS {
        return Err(os_error(code));
    }
    let area = w("Environment");
    let mut result = 0usize;
    // SAFETY: `area` lives for the call. The timeout stops a hung window from blocking
    // nodh; a program that misses the message sees the change when it restarts.
    unsafe {
        SendMessageTimeoutW(
            HWND_BROADCAST,
            WM_SETTINGCHANGE,
            0,
            area.as_ptr() as isize,
            SMTO_ABORTIFHUNG,
            5000,
            &raw mut result,
        );
    }
    Ok(())
}
