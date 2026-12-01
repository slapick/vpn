//! Administrator checks and UAC relaunch.
//!
//! TUN mode needs an elevated process, and so does the firewall kill switch.
//! Instead of asking for elevation on every action, the client offers a single
//! "restart as administrator" button: the whole process tree (GUI + sing-box)
//! is then elevated, which is also what makes child processes inherit the TUN
//! rights.

#![allow(unsafe_code)]

use anyhow::{anyhow, Result};

/// Returns `true` when the current process is elevated.
#[cfg(windows)]
pub fn is_elevated() -> bool {
    use windows_sys::Win32::Foundation::{CloseHandle, HANDLE};
    use windows_sys::Win32::Security::{
        GetTokenInformation, TokenElevation, TOKEN_ELEVATION, TOKEN_QUERY,
    };
    use windows_sys::Win32::System::Threading::{GetCurrentProcess, OpenProcessToken};

    unsafe {
        let mut token: HANDLE = std::ptr::null_mut();
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return false;
        }
        let mut elevation = TOKEN_ELEVATION { TokenIsElevated: 0 };
        let mut size = std::mem::size_of::<TOKEN_ELEVATION>() as u32;
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            &mut elevation as *mut _ as *mut _,
            size,
            &mut size,
        );
        CloseHandle(token);
        ok != 0 && elevation.TokenIsElevated != 0
    }
}

/// Non-Windows stub, keeps `cargo check` usable on CI for other targets.
#[cfg(not(windows))]
pub fn is_elevated() -> bool {
    false
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// Relaunches the current executable through the UAC prompt.
///
/// Returns `Ok(true)` when the user accepted, `Ok(false)` when the prompt was
/// cancelled, and an error for everything else.
#[cfg(windows)]
pub fn relaunch_elevated() -> Result<bool> {
    use windows_sys::Win32::UI::Shell::ShellExecuteW;
    use windows_sys::Win32::UI::WindowsAndMessaging::SW_SHOWNORMAL;

    let exe = std::env::current_exe()?;
    let operation = wide("runas");
    let file = wide(&exe.to_string_lossy());
    let parameters = wide("");
    let directory = wide(&exe.parent().unwrap_or(&exe).to_string_lossy());

    let result = unsafe {
        ShellExecuteW(
            std::ptr::null_mut(),
            operation.as_ptr(),
            file.as_ptr(),
            parameters.as_ptr(),
            directory.as_ptr(),
            SW_SHOWNORMAL,
        )
    };
    let code = result as isize;
    if code > 32 {
        Ok(true)
    } else if code == 5 {
        // ERROR_ACCESS_DENIED: the user pressed "No" on the UAC prompt.
        Ok(false)
    } else {
        Err(anyhow!("ShellExecuteW failed with code {code}"))
    }
}

/// Non-Windows stub.
#[cfg(not(windows))]
pub fn relaunch_elevated() -> Result<bool> {
    Err(anyhow!("elevation is only supported on Windows"))
}
