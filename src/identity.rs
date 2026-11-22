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

pub fn resolve_identity(exe_path: &Path) -> Result<Identity, LauncherError> {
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

    let stem = exe_path
        .file_stem()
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

    let is_default_exe_name = group_name.eq_ignore_ascii_case("agent-launcher")
        || group_name.eq_ignore_ascii_case("agent-launcher-gui");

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

    #[test]
    fn resolves_managed_mode() {
        let id = resolve_identity(Path::new(r"D:\shims\codex.exe")).unwrap();
        assert_eq!(id.mode, LaunchMode::Managed);
        assert_eq!(id.group_name, "codex");
        assert_eq!(id.self_dir, PathBuf::from(r"D:\shims"));
        assert!(!id.is_default_exe_name);
    }

    #[test]
    fn resolves_bypass_mode() {
        let id = resolve_identity(Path::new(r"D:\shims\omp!.exe")).unwrap();
        assert_eq!(id.mode, LaunchMode::Bypass);
        assert_eq!(id.group_name, "omp");
        assert_eq!(id.self_dir, PathBuf::from(r"D:\shims"));
        assert!(!id.is_default_exe_name);
    }

    #[test]
    fn detects_default_exe_name_case_insensitively() {
        let id = resolve_identity(Path::new(r"D:\shims\Agent-Launcher.exe")).unwrap();
        assert_eq!(id.mode, LaunchMode::Managed);
        assert!(id.is_default_exe_name);
    }

    #[test]
    fn rejects_empty_group_name() {
        let err = resolve_identity(Path::new(r"D:\shims\!.exe")).unwrap_err();
        assert!(matches!(err, LauncherError::InvalidExeName(_)));
    }
}
