#![cfg_attr(windows, windows_subsystem = "windows")]

use std::process;

#[cfg(windows)]
use agent_launcher::error::LauncherError;
use agent_launcher::run_with_mode;

#[cfg(windows)]
fn show_message_box(title: &str, message: &str, is_error: bool) {
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        MB_ICONERROR, MB_ICONINFORMATION, MB_OK, MessageBoxW,
    };

    let to_wide = |s: &str| -> Vec<u16> {
        OsStr::new(s).encode_wide().chain(std::iter::once(0)).collect()
    };

    let title_w = to_wide(title);
    let msg_w = to_wide(message);
    let flags = MB_OK | if is_error { MB_ICONERROR } else { MB_ICONINFORMATION };

    unsafe {
        MessageBoxW(std::ptr::null_mut(), msg_w.as_ptr(), title_w.as_ptr(), flags);
    }
}

fn main() {
    match run_with_mode(true) {
        Ok(code) => process::exit(code),
        Err(err) => {
            eprintln!("agent-launcher: {err}");
            #[cfg(windows)]
            show_message_box(
                "agent-launcher",
                &err.to_string(),
                !matches!(err, LauncherError::Usage(_)),
            );
            process::exit(err.exit_code());
        }
    }
}
