use std::path::{Path, PathBuf};

use crate::error::LauncherError;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum LaunchMode {
    Managed,
    Bypass,
}

impl LaunchMode {
    pub fn as_str(self) -> &'static str {
        match self {
            LaunchMode::Managed => "managed",
            LaunchMode::Bypass => "bypass",
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Identity {
    pub mode: LaunchMode,
    pub group_name: String,
    pub self_dir: PathBuf,
    pub is_default_exe_name: bool,
}

pub fn current_identity() -> Result<Identity, LauncherError> {
    #[cfg(target_os = "linux")]
    {
        use std::ffi::OsStr;
        use std::os::unix::ffi::OsStrExt;

        // AT_EXECFN preserves the invoked symlink, unlike /proc/self/exe or a caller-set argv[0].
        let invoked = OsStr::from_bytes(rustix::param::linux_execfn().to_bytes());
        if !invoked.is_empty() {
            let path = std::path::absolute(invoked).map_err(LauncherError::CurrentExe)?;
            return resolve_identity(&path);
        }
    }
    resolve_identity(&std::env::current_exe().map_err(LauncherError::CurrentExe)?)
}

fn resolve_identity(exe_path: &Path) -> Result<Identity, LauncherError> {
    let self_dir = exe_path
        .parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .ok_or_else(|| {
            LauncherError::InvalidExeName(format!(
                "executable '{}' has no parent directory",
                exe_path.display()
            ))
        })?;

    let name = if cfg!(windows) {
        exe_path.file_stem()
    } else {
        exe_path.file_name()
    };
    let stem = name
        .and_then(|s| s.to_str())
        .ok_or_else(|| {
            LauncherError::InvalidExeName(format!(
                "executable '{}' has no valid UTF-8 file stem",
                exe_path.display()
            ))
        })?;

    let (mode, group_name) = if let Some(stripped) = stem.strip_suffix('!') {
        (LaunchMode::Bypass, stripped.to_string())
    } else {
        (LaunchMode::Managed, stem.to_string())
    };

    if group_name.is_empty() {
        return Err(LauncherError::InvalidExeName(format!(
            "executable '{}' has an empty group name",
            exe_path.display()
        )));
    }

    let is_default_exe_name = ["agent-launcher", "agent-launcher-gui"]
        .iter()
        .any(|name| {
            if cfg!(windows) {
                group_name.eq_ignore_ascii_case(name)
            } else {
                group_name == *name
            }
        });

    Ok(Identity {
        mode,
        group_name,
        self_dir,
        is_default_exe_name,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn shim(name: &str) -> PathBuf {
        Path::new("shims").join(format!("{name}{}", std::env::consts::EXE_SUFFIX))
    }

    #[test]
    fn resolves_managed_mode() {
        let id = resolve_identity(&shim("codex")).unwrap();
        assert_eq!(id.mode, LaunchMode::Managed);
        assert_eq!(id.group_name, "codex");
        assert_eq!(id.self_dir, Path::new("shims"));
        assert!(!id.is_default_exe_name);
    }

    #[test]
    fn resolves_bypass_mode() {
        let id = resolve_identity(&shim("omp.v2!")).unwrap();
        assert_eq!(id.mode, LaunchMode::Bypass);
        assert_eq!(id.group_name, "omp.v2");
        assert_eq!(id.self_dir, Path::new("shims"));
        assert!(!id.is_default_exe_name);
    }

    #[test]
    fn detects_default_exe_name_with_platform_case_rules() {
        let id = resolve_identity(&shim("Agent-Launcher")).unwrap();
        assert_eq!(id.mode, LaunchMode::Managed);
        assert_eq!(id.is_default_exe_name, cfg!(windows));
        assert!(resolve_identity(&shim("agent-launcher-gui")).unwrap().is_default_exe_name);
    }

    #[test]
    fn rejects_empty_group_name() {
        let err = resolve_identity(&shim("!")).unwrap_err();
        assert!(matches!(err, LauncherError::InvalidExeName(_)));
    }
}
