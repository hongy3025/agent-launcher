use std::ffi::OsStr;
use std::path::Path;
use std::process::{Command, Stdio};

#[cfg(unix)]
use std::os::unix::process::CommandExt;
#[cfg(windows)]
use std::os::windows::process::CommandExt;

use crate::error::LauncherError;

#[cfg(windows)]
const CREATE_NO_WINDOW: u32 = 0x0800_0000;

#[cfg(windows)]
fn is_batch_script(path: &Path) -> bool {
    path.extension()
        .and_then(OsStr::to_str)
        .is_some_and(|ext| ext.eq_ignore_ascii_case("bat") || ext.eq_ignore_ascii_case("cmd"))
}

pub fn build_command(
    resolved_path: &Path,
    envs: &[(String, String)],
    override_path: Option<&OsStr>,
    gui_mode: bool,
) -> Command {
    #[cfg(windows)]
    let mut cmd = if is_batch_script(resolved_path) {
        let mut c = Command::new("cmd.exe");
        c.arg("/d").arg("/c").arg(resolved_path);
        c
    } else {
        Command::new(resolved_path)
    };

    #[cfg(unix)]
    let mut cmd = Command::new(resolved_path);

    if gui_mode {
        cmd.stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        #[cfg(windows)]
        cmd.creation_flags(CREATE_NO_WINDOW);
        #[cfg(unix)]
        cmd.process_group(0);
    } else {
        cmd.stdin(Stdio::inherit())
            .stdout(Stdio::inherit())
            .stderr(Stdio::inherit());
    }

    for (key, val) in envs {
        cmd.env(key, val);
    }

    if let Some(new_path) = override_path {
        cmd.env("PATH", new_path);
    }

    cmd
}

#[cfg(windows)]
fn ignore_ctrl_c() {
    unsafe {
        windows_sys::Win32::System::Console::SetConsoleCtrlHandler(None, 1);
    }
}

pub fn run_child(mut cmd: Command, resolved_path: &Path, gui_mode: bool) -> Result<i32, LauncherError> {
    if gui_mode {
        cmd.spawn().map_err(|source| LauncherError::SpawnFailed {
            program: resolved_path.to_path_buf(),
            source,
        })?;
        return Ok(0);
    }

    // Replace the shim so the caller observes the target's PID, signals and exit status.
    #[cfg(unix)]
    return Err(LauncherError::SpawnFailed {
        source: cmd.exec(),
        program: resolved_path.to_path_buf(),
    });

    #[cfg(windows)]
    run_console(cmd, resolved_path)
}

#[cfg(windows)]
fn run_console(mut cmd: Command, resolved_path: &Path) -> Result<i32, LauncherError> {
    ignore_ctrl_c();
    let mut child = cmd
        .spawn()
        .map_err(|source| LauncherError::SpawnFailed {
            program: resolved_path.to_path_buf(),
            source,
        })?;

    let status = child
        .wait()
        .map_err(|source| LauncherError::WaitFailed {
            program: resolved_path.to_path_buf(),
            source,
        })?;

    Ok(status.code().unwrap_or(1))
}
